//! Query orchestration: search backends, row assembly, scoped view
//! computation and scope routing helpers.
//!
//! Operates on [`KernelState`] and returns plain view-model rows/snapshots.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use pipit_protocol::view::LauncherItem;

use crate::commands::{Action, CatalogSourcePolicy, SearchResult};
use crate::dynamic_query::{
    DynamicQueryDecision, DynamicQueryMode, DynamicQueryRequest, InlineQuerySlot,
    MAX_INLINE_RESULTS_PER_SCOPE, decide_dynamic_query,
};
use crate::frecency::Frecency;
use crate::plugin_packages;
use crate::scopes;
use crate::search_history;
use crate::settings::AppSettings;
use crate::source_hints;
use crate::{demo_data, settings};

use super::navigation::{dynamic_result_id, inline_result_id};
use super::plugins::{
    DynamicScopePreflight, cancel_inline_batches_for_state, dynamic_query_fields,
    dynamic_scope_preflight, guidance_result_for, is_trusted_inline_plugin,
    map_dynamic_item_action, map_dynamic_secondary_actions, submit_dynamic_plugin_query,
    update_inline_query,
};
use super::state::{KernelState, SearchBackend};

/// Group used for trusted first-party inline provider results. It maps to the
/// first section so inline answers stay above local results in global search.
pub const INLINE_PLUGIN_GROUP: &str = "内联插件";
/// Group and section header used for browser history hits from the bundled
/// `com.pipit.web-search` plugin so they never mix with generic web links.
pub const HISTORY_GROUP: &str = "浏览器历史";
pub const WEB_SEARCH_PLUGIN_ID: &str = "com.pipit.web-search";

fn inline_result_group(plugin_id: &str, raw_scope_id: &str) -> &'static str {
    if plugin_id == WEB_SEARCH_PLUGIN_ID && raw_scope_id == "history" {
        HISTORY_GROUP
    } else {
        INLINE_PLUGIN_GROUP
    }
}

/// Host-owned catalog sources that may run for `scope_id`. Global `all`
/// follows the configurable default-search toggles; a locked tab enables only
/// its own source so deep searches stay lazy and fast.
pub fn catalog_source_policy_for_scope(
    registry: &scopes::ScopeRegistry,
    settings: &AppSettings,
    scope_id: &str,
) -> CatalogSourcePolicy {
    let normalized = registry.normalize_scope_id(scope_id);
    let is_all = normalized == "all";
    let in_apps = normalized == "apps";
    let in_files = normalized == "files" || normalized.starts_with("files:");
    let plugin_scope = match registry.get(&normalized).map(|scope| &scope.provider) {
        Some(scopes::ScopeProvider::PluginScoped {
            plugin_id,
            scope_id,
            ..
        }) => Some((plugin_id.as_str(), scope_id.as_str())),
        _ => None,
    };
    let in_windows = plugin_scope == Some(("com.pipit.system-tools", "windows"));
    let in_processes = plugin_scope == Some(("com.pipit.system-tools", "processes"));
    CatalogSourcePolicy {
        apps: settings.plugins.apps
            && ((is_all && settings.default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_APPS))
                || in_apps),
        files: settings.plugins.files
            && ((is_all && settings.default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_FILES))
                || in_files),
        windows: settings.plugins.windows
            && ((is_all
                && settings.default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_WINDOWS))
                || in_windows),
        processes: settings.plugins.processes
            && ((is_all
                && settings.default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_PROCESSES))
                || in_processes),
    }
}

/// Implicit (debounced) content scans only run in the files/content scopes or
/// when the user explicitly includes 文件内容 in the global default search.
/// Explicit `in:` / `find:` queries are handled separately and always work.
pub fn scope_allows_implicit_content_scan(
    registry: &scopes::ScopeRegistry,
    settings: &AppSettings,
    scope_id: &str,
) -> bool {
    if !settings.plugins.files {
        return false;
    }
    let normalized = registry.normalize_scope_id(scope_id);
    normalized == "files"
        || normalized == "files:content"
        || (normalized == "all"
            && settings.default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_CONTENT))
}

fn plugin_result_for_item(
    plugin: &plugin_packages::InstalledPlugin,
    item: &pipit_protocol::rpc::DynamicPluginItem,
    id: u64,
    group: &str,
) -> SearchResult {
    let action = match map_dynamic_item_action(&plugin.package, item) {
        Ok(action) => action,
        Err(error) => Action::Unsupported(format!("插件动作不可执行：{error}")),
    };
    let secondary_actions = map_dynamic_secondary_actions(&plugin.package, item);
    SearchResult {
        item: LauncherItem {
            id,
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            description: String::new(),
            group: group.to_owned(),
            icon_text: plugin
                .package
                .name
                .chars()
                .next()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "W".to_owned()),
            icon_kind: item.icon_kind.clone(),
            accent: 4,
            shortcut: "Enter".to_owned(),
            is_header: false,
            icon: None,
        },
        action,
        secondary_actions,
        plugin_id: Some(plugin.package.id.clone()),
        telemetry_id: Some(plugin.package.id.clone()),
    }
}

fn build_inline_results(state: &KernelState) -> Vec<SearchResult> {
    build_inline_results_filtered(state, None)
}

fn build_inline_results_filtered(
    state: &KernelState,
    scope_filter: Option<(&str, &str)>,
) -> Vec<SearchResult> {
    let mut results = Vec::new();
    for (slot_index, slot) in state.inline_query.slots.iter().enumerate() {
        if slot.request.query != state.inline_query.query {
            continue;
        }
        if scope_filter.is_some_and(|(plugin_id, raw_scope_id)| {
            slot.request.plugin_id != plugin_id || slot.request.raw_scope_id != raw_scope_id
        }) {
            continue;
        }
        let Some(plugin) = state.installed_plugins.iter().find(|installed| {
            is_trusted_inline_plugin(installed) && installed.package.id == slot.request.plugin_id
        }) else {
            continue;
        };
        let group = inline_result_group(&slot.request.plugin_id, &slot.request.raw_scope_id);
        for (item_index, item) in slot
            .items
            .iter()
            .take(MAX_INLINE_RESULTS_PER_SCOPE)
            .enumerate()
        {
            results.push(plugin_result_for_item(
                plugin,
                item,
                inline_result_id(slot_index, item_index),
                group,
            ));
        }
    }
    results
}

/// 以尾随空白结尾的 `FillQuery` 表示“进入工具并等待参数”的导航 token；
/// 冒号前缀（如 `g:`）返回对应网页引擎的友好标签。
pub fn tool_prefix_label(prefix: &str) -> Option<&str> {
    let trimmed = prefix.trim_end();
    if let Some(web) = crate::commands::parse_web_tool_query(trimmed)
        && web.argument.is_empty()
    {
        return Some(web.engine.label);
    }
    (!trimmed.is_empty() && trimmed.len() < prefix.len()).then_some(trimmed)
}

pub fn status_for_state(state: &KernelState) -> String {
    match &state.active_tool {
        Some(tool) => format!("{} · 输入参数后 Enter · Backspace 退出", tool.label),
        None => state.status_hint.clone(),
    }
}

/// 首页空查询时的历史查询行。
///
/// 「建议」= 最常用，「最近」= 最近用过且不与「建议」重复。
/// 回车把查询词填回输入框（`Action::FillSearchQuery`），不直接执行。
pub fn search_history_rows(history: &search_history::SearchHistory) -> Vec<SearchResult> {
    const PER_GROUP: usize = 5;
    const SUGGESTED_ID_BASE: u64 = u64::MAX - 700;
    const RECENT_ID_BASE: u64 = u64::MAX - 720;

    let suggested = history.most_used_entries(PER_GROUP);
    let mut rows = Vec::with_capacity(PER_GROUP * 2);
    for (index, record) in suggested.iter().enumerate() {
        rows.push(search_history_result(
            record,
            "建议",
            SUGGESTED_ID_BASE - index as u64,
            history,
        ));
    }
    let mut recent_index = 0u64;
    for record in history.recent_entries(PER_GROUP * 2) {
        if suggested.iter().any(|item| item.query == record.query) {
            continue;
        }
        if recent_index >= PER_GROUP as u64 {
            break;
        }
        rows.push(search_history_result(
            &record,
            "最近",
            RECENT_ID_BASE - recent_index,
            history,
        ));
        recent_index += 1;
    }
    rows
}

pub fn search_history_result(
    record: &search_history::HistoryRecord,
    group: &str,
    id: u64,
    history: &search_history::SearchHistory,
) -> SearchResult {
    let meta = record.meta.as_ref();
    let kind_label = meta
        .map(|meta| meta.kind_label.trim())
        .filter(|label| !label.is_empty());
    let subtitle = match kind_label {
        Some(label) => format!("{group} · {label}"),
        None => format!("{group} · 搜索记录"),
    };
    let icon_kind = meta
        .map(|meta| meta.icon_kind.as_str())
        .filter(|kind| !kind.is_empty())
        .unwrap_or("history");
    let icon_text = meta
        .map(|meta| meta.icon_text.as_str())
        .filter(|text| !text.is_empty())
        .unwrap_or("史");
    let accent = meta.map_or(4, |meta| meta.accent);
    SearchResult {
        item: LauncherItem {
            id,
            title: record.query.clone(),
            subtitle,
            description: "你之前执行过的搜索词；回车填入搜索框，右键或 Ctrl+K 可删除这条记录。"
                .to_owned(),
            group: group.to_owned(),
            icon_text: icon_text.to_owned(),
            icon_kind: icon_kind.to_owned(),
            accent,
            shortcut: String::new(),
            icon: history.icon_for_record(record),
            is_header: false,
        },
        action: Action::FillSearchQuery(record.query.clone()),
        plugin_id: None,
        telemetry_id: None,
        secondary_actions: Vec::new(),
    }
}

pub fn search_backend(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    search_backend_with_home(
        backend,
        frecency,
        search_history,
        settings,
        query,
        query.trim().is_empty(),
    )
}

pub fn search_backend_with_home(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
    home: bool,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    search_backend_with_policy(
        backend,
        frecency,
        search_history,
        settings,
        query,
        home,
        CatalogSourcePolicy::ALL,
    )
}

pub fn search_backend_with_policy(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
    home: bool,
    policy: CatalogSourcePolicy,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    match backend {
        SearchBackend::Demo(items) => (demo_data::filter(items, query), Vec::new()),
        SearchBackend::Commands(catalog) => {
            let (mut results, is_home) = if home {
                (
                    catalog.home_suggestions_with_settings(frecency, settings),
                    true,
                )
            } else if query.trim().is_empty() {
                (catalog.browse_with_source_policy(settings, policy), false)
            } else {
                (
                    catalog.search_with_source_policy(query, frecency, settings, policy),
                    false,
                )
            };
            // 首页空查询时把历史查询前置：「建议」= 最常用，「最近」= 最近用过。
            // 回车填充该查询词到输入框，复用已有的 FillQuery 动作。
            if is_home && settings.search_history_enabled {
                let mut history = search_history_rows(search_history);
                if !history.is_empty() {
                    history.extend(results);
                    results = history;
                }
            }
            let rows = rows_for_results_with_home(&results, settings.suggestions.limit, is_home);
            (rows, results)
        }
    }
}

pub fn rows_for_results(
    results: &[SearchResult],
    query: &str,
    home_limit: usize,
) -> Vec<LauncherItem> {
    rows_for_results_with_home(results, home_limit, query.trim().is_empty())
}

pub fn rows_for_results_with_home(
    results: &[SearchResult],
    home_limit: usize,
    home: bool,
) -> Vec<LauncherItem> {
    if home {
        let limit = home_limit.clamp(
            settings::MIN_SUGGESTION_LIMIT,
            settings::MAX_SUGGESTION_LIMIT,
        );
        return results
            .iter()
            .take(limit)
            .map(|result| result.item.clone())
            .collect();
    }

    // Group non-empty search results into Raycast-style categories with subtle section headers.
    let mut sections: Vec<(&'static str, Vec<LauncherItem>)> = vec![
        ("内联结果", Vec::new()),
        (HISTORY_GROUP, Vec::new()),
        ("计算与转换", Vec::new()),
        ("开发工具", Vec::new()),
        ("应用", Vec::new()),
        ("插件", Vec::new()),
        ("文件夹", Vec::new()),
        ("文件", Vec::new()),
        ("文件内容", Vec::new()),
        ("命令与系统", Vec::new()),
        ("窗口与进程", Vec::new()),
        ("剪贴板", Vec::new()),
        ("网页与链接", Vec::new()),
        ("软件设置", Vec::new()),
    ];
    for result in results {
        let slot = section_index_for_group(&result.item.group);
        sections[slot].1.push(result.item.clone());
    }

    let mut rows = Vec::with_capacity(results.len() + sections.len());
    for (idx, (title, items)) in sections.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        rows.push(LauncherItem {
            id: u64::MAX - 900 - idx as u64,
            title: title.to_owned(),
            subtitle: String::new(),
            description: String::new(),
            group: String::new(),
            icon_text: String::new(),
            icon_kind: String::new(),
            accent: 0,
            shortcut: String::new(),
            icon: None,
            is_header: true,
        });
        rows.extend(items);
    }
    rows
}

pub fn rows_for_search_results(
    results: &[SearchResult],
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    active_scope_id: &str,
    raw_query: &str,
) -> (Vec<LauncherItem>, HashMap<u64, String>) {
    let grouped = rows_for_results_with_home(results, settings.suggestions.limit, false);
    let preview_limit = settings.results.section_limit;
    // K7″：全局面板里输入裸剪贴板关键词时，剪贴板分组就是直出列表本身
    // （页面入口 + 最多 20 条历史），不做 section_limit 预览截断。
    let clipboard_direct =
        active_scope_id == "all" && crate::commands::is_clipboard_keyword(raw_query);
    let hide_section_headers = active_scope_id == "clipboard"
        || (!results.is_empty()
            && registry.get(active_scope_id).is_some_and(|scope| {
                scope.parent_id.is_some() && registry.children_of(active_scope_id).is_empty()
            })
            && results.iter().all(|result| {
                registry.scope_for_group(&result.item.group) == Some(active_scope_id)
            }));
    let mut rows = Vec::with_capacity(grouped.len() + 4);
    let mut more_scopes = HashMap::new();
    let mut index = 0usize;
    let mut more_index = 0u64;
    while index < grouped.len() {
        if !grouped[index].is_header {
            rows.push(grouped[index].clone());
            index += 1;
            continue;
        }
        let mut header = grouped[index].clone();
        index += 1;
        let section_start = index;
        while index < grouped.len() && !grouped[index].is_header {
            index += 1;
        }
        let items = &grouped[section_start..index];
        if items
            .iter()
            .any(|item| item.group == "文件" || item.group == "路径")
        {
            header.title = if active_scope_id.starts_with("files") {
                "名称".to_owned()
            } else {
                "文件名称".to_owned()
            };
        } else if items.iter().any(|item| item.group == "文件内容") {
            header.title = if active_scope_id.starts_with("files") {
                "内容".to_owned()
            } else {
                "文件内容".to_owned()
            };
        }
        let target_scope = items
            .iter()
            .find_map(|item| registry.scope_for_group(&item.group))
            .map(str::to_owned);
        let clip_direct_section = clipboard_direct && target_scope.as_deref() == Some("clipboard");
        let should_preview = target_scope
            .as_deref()
            .is_some_and(|target| target != active_scope_id)
            && !clip_direct_section;
        let shown = if should_preview {
            items.len().min(preview_limit)
        } else {
            items.len()
        };
        if !hide_section_headers {
            rows.push(header);
        }
        rows.extend(items.iter().take(shown).cloned());
        if shown < items.len()
            && let Some(target) = target_scope
        {
            let id = u64::MAX - 100_000 - more_index;
            more_index += 1;
            rows.push(LauncherItem {
                id,
                title: "查看全部".to_owned(),
                subtitle: String::new(),
                description: format!(
                    "进入 {} 查看这一类的全部结果",
                    registry.display_label(&target)
                ),
                group: registry.display_label(&target),
                icon_text: "›".to_owned(),
                icon_kind: "search".to_owned(),
                accent: 4,
                shortcut: "Enter".to_owned(),
                icon: None,
                is_header: false,
            });
            more_scopes.insert(id, target);
        }
    }
    (rows, more_scopes)
}

pub const SOURCE_HINTS_HEADER_ID: u64 = u64::MAX - 200_100;

pub fn append_source_hints(
    rows: &mut Vec<LauncherItem>,
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    resolved: &scopes::ResolvedQuery,
    active_tool: bool,
    raw_query: &str,
) -> HashMap<u64, String> {
    if !settings.source_hints
        || active_tool
        || resolved.inline_triggered
        || resolved.scope_id != "all"
        || raw_query.trim().is_empty()
    {
        return HashMap::new();
    }
    let candidates = registry.suggest_candidates();
    let hints = source_hints::generate_source_hints(
        settings.source_hints,
        &resolved.scope_id,
        resolved.inline_triggered,
        active_tool,
        raw_query,
        &candidates,
    );
    if hints.is_empty() {
        return HashMap::new();
    }
    rows.push(LauncherItem {
        id: SOURCE_HINTS_HEADER_ID,
        title: source_hints::SOURCE_HINTS_GROUP_TITLE.to_owned(),
        subtitle: String::new(),
        description: String::new(),
        group: String::new(),
        icon_text: String::new(),
        icon_kind: String::new(),
        accent: 0,
        shortcut: String::new(),
        icon: None,
        is_header: true,
    });
    let mut map = HashMap::with_capacity(hints.len());
    for hint in hints {
        rows.push(hint.to_launcher_item());
        map.insert(hint.row_id, hint.target_scope_id.clone());
    }
    map
}

pub fn assemble_scoped_rows(
    filtered: &[SearchResult],
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    resolved: &scopes::ResolvedQuery,
    active_tool: bool,
    raw_query: &str,
) -> (
    Vec<LauncherItem>,
    HashMap<u64, String>,
    HashMap<u64, String>,
) {
    let (mut rows, more_scopes) =
        rows_for_search_results(filtered, settings, registry, &resolved.scope_id, raw_query);
    let source_hints = append_source_hints(
        &mut rows,
        settings,
        registry,
        resolved,
        active_tool,
        raw_query,
    );
    (rows, more_scopes, source_hints)
}

pub fn section_index_for_group(group: &str) -> usize {
    match group {
        INLINE_PLUGIN_GROUP => 0,
        HISTORY_GROUP => 1,
        "计算" | "换算" | "转换" => 2,
        "开发工具" | "工具" => 3,
        "应用" => 4,
        "插件" => 5,
        "文件夹" => 6,
        "文件" | "路径" => 7,
        "文件内容" => 8,
        "系统" | "系统设置" | "电源" => 9,
        "窗口" | "窗口管理" | "进程" => 10,
        "剪贴板" => 11,
        "网页" | "快捷链接" => 12,
        "Pipit" | "设置" => 13,
        _ => 12,
    }
}

pub fn first_selectable_key(rows: &[LauncherItem]) -> Option<u64> {
    rows.iter().find(|row| !row.is_header).map(|row| row.id)
}

pub fn default_selection_for_rows(
    rows: &[LauncherItem],
    source_hints: &HashMap<u64, String>,
) -> Option<u64> {
    rows.iter()
        .find(|row| !row.is_header && !source_hints.contains_key(&row.id))
        .map(|row| row.id)
        .or_else(|| {
            rows.iter()
                .find(|row| !row.is_header && source_hints.contains_key(&row.id))
                .map(|row| row.id)
        })
        .or_else(|| first_selectable_key(rows))
}

pub fn content_search_placeholder(needle: &str) -> SearchResult {
    let item = LauncherItem {
        id: u64::MAX - 60,
        title: if needle.chars().count() < 2 {
            "输入关键词以搜索文件内容".to_owned()
        } else {
            format!("正在文件内容中搜索 “{needle}”…")
        },
        subtitle: "支持 txt / md / rs / py / js / ts / json / toml / log 等文本文件".to_owned(),
        description: "在后台线程有界扫描常用目录和自定义项目目录（≤512 KiB/文件）。".to_owned(),
        group: "文件内容".to_owned(),
        icon_text: "文".to_owned(),
        icon_kind: "content".to_owned(),
        accent: 0,
        shortcut: String::new(),
        icon: None,
        is_header: false,
    };
    SearchResult {
        item,
        action: Action::OpenSearchFoldersFile,
        plugin_id: None,
        telemetry_id: None,
        secondary_actions: Vec::new(),
    }
}

/// K2⁗: one query-scoped base snapshot. Chip counts and rows are both derived
/// from it, never from the active tab or a previous query's results.
struct ScopeBase<'a> {
    state: &'a KernelState,
    registry: &'a scopes::ScopeRegistry,
    local: &'a [SearchResult],
    inline: &'a [SearchResult],
    web_links: &'a [SearchResult],
    clipboard: &'a [SearchResult],
    effective_query: &'a str,
    limit: usize,
}

fn inline_scope_slot<'a>(state: &'a KernelState, scope_id: &str) -> Option<&'a InlineQuerySlot> {
    if state.inline_query.query.is_empty() {
        return None;
    }
    state.inline_query.slots.iter().find(|slot| {
        slot.request.query == state.inline_query.query && slot.request.resolved_scope_id == scope_id
    })
}

fn inline_scope_is_enabled(state: &KernelState, scope_id: &str) -> bool {
    state.installed_plugins.iter().any(|installed| {
        is_trusted_inline_plugin(installed)
            && installed.package.scopes.iter().any(|scope| {
                scope.inline && format!("{}:{}", installed.package.id, scope.id) == scope_id
            })
    })
}

fn inline_slot_rows(state: &KernelState, slot: &InlineQuerySlot) -> Vec<SearchResult> {
    build_inline_results_filtered(
        state,
        Some((
            slot.request.plugin_id.as_str(),
            slot.request.raw_scope_id.as_str(),
        )),
    )
}

fn inline_slot_count(slot: &InlineQuerySlot) -> usize {
    slot.items.len().min(MAX_INLINE_RESULTS_PER_SCOPE)
}

fn descendant_inline_slots<'a>(
    state: &'a KernelState,
    registry: &scopes::ScopeRegistry,
    scope_id: &str,
) -> Vec<&'a InlineQuerySlot> {
    if state.inline_query.query.is_empty() {
        return Vec::new();
    }
    state
        .inline_query
        .slots
        .iter()
        .filter(|slot| {
            slot.request.query == state.inline_query.query
                && slot.request.resolved_scope_id != scope_id
                && registry.active_ancestor_id(&slot.request.resolved_scope_id) == Some(scope_id)
        })
        .collect()
}

/// Clipboard rows the 剪贴板 scope shows for this query: the full inline
/// history directly below the search box (no secondary page entry), sorted
/// pinned first then newest, filtered by the search text when non-empty.
fn clipboard_scope_rows(state: &KernelState, effective_query: &str) -> Vec<SearchResult> {
    if !state.settings.plugins.clipboard {
        return Vec::new();
    }
    let trimmed = effective_query.trim();
    let filter = if trimmed.is_empty() || crate::commands::is_clipboard_keyword(trimmed) {
        ""
    } else {
        trimmed
    };
    let limit = state.settings.results.limit.max(1);
    match &state.backend {
        SearchBackend::Commands(catalog) => catalog.clipboard_history_results(filter, limit),
        SearchBackend::Demo(_) => Vec::new(),
    }
}

/// Web engine search links belong to the 网页 scope for every query text; they
/// are only generated when the bundled web-search plugin is installed/enabled.
fn scoped_web_links(state: &KernelState, effective_query: &str) -> Vec<SearchResult> {
    let installed = state
        .installed_plugins
        .iter()
        .any(|plugin| plugin.enabled && plugin.package.id == WEB_SEARCH_PLUGIN_ID);
    if !installed
        || !state.settings.plugins.web_search
        || !state.settings.web_search.show_in_results
        || effective_query.trim().is_empty()
    {
        return Vec::new();
    }
    crate::commands::enabled_web_search_results(effective_query.trim(), &state.settings.web_search)
}

fn global_content_enabled(state: &KernelState) -> bool {
    state.settings.plugins.files
        && state
            .settings
            .default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_CONTENT)
}

fn scope_row_count(base: &ScopeBase<'_>, scope_id: &str) -> usize {
    if scope_id == "all" {
        let mut count = base.inline.len() + base.local.len();
        if global_content_enabled(base.state) {
            count += base.state.content_hits.len();
        }
        return count.min(base.limit);
    }
    if scope_id == "clipboard" {
        return base.clipboard.len().min(base.limit);
    }
    if let Some(slot) = inline_scope_slot(base.state, scope_id) {
        return inline_slot_count(slot).min(base.limit);
    }
    let mut count = base
        .local
        .iter()
        .filter(|result| base.registry.result_matches_scope(scope_id, result))
        .count();
    if scope_id == "web" {
        count += base.web_links.len();
    }
    if scope_id == "files" || scope_id == "files:content" {
        count += base.state.content_hits.len();
    }
    for slot in descendant_inline_slots(base.state, base.registry, scope_id) {
        count += inline_slot_count(slot);
    }
    if matches!(
        base.registry.get(scope_id).map(|scope| &scope.provider),
        Some(scopes::ScopeProvider::PluginScoped { .. })
    ) {
        count += base
            .registry
            .build_plugin_scope_results(scope_id, base.effective_query)
            .len();
    }
    count.min(base.limit)
}

fn scope_rows_for(base: &ScopeBase<'_>, scope_id: &str) -> Vec<SearchResult> {
    if scope_id == "all" {
        let mut rows = base.inline.to_vec();
        rows.extend(base.local.iter().cloned());
        if global_content_enabled(base.state) {
            rows.extend(base.state.content_hits.iter().cloned());
        }
        return rows;
    }
    if scope_id == "clipboard" {
        return base.clipboard.to_vec();
    }
    if let Some(slot) = inline_scope_slot(base.state, scope_id) {
        return inline_slot_rows(base.state, slot);
    }
    let mut rows: Vec<SearchResult> = base
        .local
        .iter()
        .filter(|result| base.registry.result_matches_scope(scope_id, result))
        .cloned()
        .collect();
    if scope_id == "web" {
        rows.extend(base.web_links.iter().cloned());
    }
    if scope_id == "files" || scope_id == "files:content" {
        rows.extend(base.state.content_hits.iter().cloned());
    }
    for slot in descendant_inline_slots(base.state, base.registry, scope_id) {
        rows.extend(inline_slot_rows(base.state, slot));
    }
    if matches!(
        base.registry.get(scope_id).map(|scope| &scope.provider),
        Some(scopes::ScopeProvider::PluginScoped { .. })
    ) {
        let plugin_scoped = base
            .registry
            .build_plugin_scope_results(scope_id, base.effective_query);
        for (idx, mut res) in plugin_scoped.into_iter().enumerate() {
            res.item.id = u64::MAX - 200 - idx as u64;
            rows.push(res);
        }
    }
    rows
}

fn write_scope_view(state: &mut KernelState, view: &scopes::ScopeView) {
    state.visible_primary_scope_ids = view.primary.iter().map(|chip| chip.key.clone()).collect();
    state.visible_sub_scope_ids = view.sub.iter().map(|chip| chip.key.clone()).collect();
}

fn active_fallback_status(registry: &scopes::ScopeRegistry, scope_id: &str) -> String {
    if scope_id == "all" {
        "已切回 全部".to_owned()
    } else {
        format!("已切回 {}", registry.display_label(scope_id))
    }
}

pub fn compute_scoped_view(
    state: &mut KernelState,
    raw_query: &str,
    resolved: &scopes::ResolvedQuery,
    show_home: bool,
    reuse_cached_base: bool,
    dynamic_query_mode: DynamicQueryMode,
) -> (
    Vec<LauncherItem>,
    Vec<SearchResult>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    String,
    String,
) {
    compute_scoped_view_inner(
        state,
        raw_query,
        resolved,
        show_home,
        reuse_cached_base,
        dynamic_query_mode,
        true,
    )
}

fn compute_scoped_view_inner(
    state: &mut KernelState,
    raw_query: &str,
    resolved: &scopes::ResolvedQuery,
    show_home: bool,
    reuse_cached_base: bool,
    dynamic_query_mode: DynamicQueryMode,
    allow_fallback: bool,
) -> (
    Vec<LauncherItem>,
    Vec<SearchResult>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    String,
    String,
) {
    if show_home {
        let policy = catalog_source_policy_for_scope(&state.scope_registry, &state.settings, "all");
        let (all_rows, all_results) = search_backend_with_policy(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            raw_query,
            true,
            policy,
        );
        state.full_results = all_results.clone();
        state.full_results_query.clear();
        state.full_results_scope.clear();
        state.more_scopes.clear();
        state.source_hints.clear();
        state.content_hit_count = 0;
        state.content_hits.clear();
        if !state.dynamic_plugin_scope_id.is_empty()
            || state.dynamic_plugin_owner.is_some()
            || state.dynamic_query_debounce.pending().is_some()
            || state.inline_query.is_active()
        {
            let mut fields = dynamic_query_fields(state);
            fields.reset_snapshot();
            fields.reset_inline();
        }
        let scope_view = scopes::ScopeView::compute(
            &state.scope_registry,
            &state.settings,
            &all_results,
            &[],
            "all",
            true,
        );
        write_scope_view(state, &scope_view);
        return (
            all_rows,
            all_results,
            scope_view.primary,
            scope_view.sub,
            String::new(),
            scopes::DEFAULT_PLACEHOLDER.to_owned(),
        );
    }

    if resolved.scope_id == "all"
        && !resolved.inline_triggered
        && state.settings.plugins.web_search
        && let Some(web) = crate::commands::parse_web_tool_query(raw_query)
    {
        if !state.dynamic_plugin_scope_id.is_empty() || state.dynamic_plugin_owner.is_some() {
            dynamic_query_fields(state).reset_snapshot();
        }
        state.full_results.clear();
        state.full_results_query.clear();
        state.more_scopes.clear();
        state.source_hints.clear();
        state.content_hit_count = 0;
        state.content_hits.clear();
        state.visible_primary_scope_ids.clear();
        state.visible_sub_scope_ids.clear();
        let mut results = Vec::new();
        if web.argument.is_empty() {
            state.dynamic_query_debounce.cancel();
            cancel_inline_batches_for_state(state);
            state.inline_query.reset();
            results.push(crate::commands::web_tool_guide_result(&web));
        } else {
            results.push(crate::commands::web_tool_search_result(&web));
            crate::kernel::plugins::update_inline_query_for_scope(
                state,
                WEB_SEARCH_PLUGIN_ID,
                "history",
                &web.argument,
                dynamic_query_mode,
            );
            results.extend(build_inline_results_filtered(
                state,
                Some((WEB_SEARCH_PLUGIN_ID, "history")),
            ));
        }
        results.truncate(state.settings.results.limit);
        // Tool mode never shows scope tabs; keep the search row first and
        // place browser history hits directly below it.
        let mut rows = Vec::with_capacity(results.len() + 1);
        if let Some(first) = results.first() {
            rows.push(first.item.clone());
        }
        if results.len() > 1 {
            rows.push(LauncherItem {
                id: u64::MAX - 900 - 1,
                title: HISTORY_GROUP.to_owned(),
                subtitle: String::new(),
                description: String::new(),
                group: String::new(),
                icon_text: String::new(),
                icon_kind: String::new(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: true,
            });
            rows.extend(results[1..].iter().map(|result| result.item.clone()));
        }
        let placeholder = format!("在 {} 中搜索浏览器历史…", web.engine.label);
        return (
            rows,
            results,
            Vec::new(),
            Vec::new(),
            String::new(),
            placeholder,
        );
    }

    // K2⁗: the cache key is the trimmed raw query text plus the resolved scope,
    // because global "全部" and locked tabs now search different source sets.
    let query_key = raw_query.trim();
    // The needle comes from the resolved query: an unscoped keyword routes to
    // its stripped effective query, while a locked non-clipboard scope keeps
    // its keywords verbatim as filter words.
    let base_query = resolved.effective_query.as_str();
    let source_policy =
        catalog_source_policy_for_scope(&state.scope_registry, &state.settings, &resolved.scope_id);
    let allows_content = scope_allows_implicit_content_scan(
        &state.scope_registry,
        &state.settings,
        &resolved.scope_id,
    );
    let cache_scope = resolved.scope_id.clone();
    // A non-empty query with zero local hits is still a valid cached base;
    // otherwise inline completions would re-run the catalog search each time.
    let can_reuse = reuse_cached_base
        && state.full_results_query == query_key
        && (state.full_results_scope == cache_scope || state.full_results_scope.is_empty())
        && (!query_key.is_empty() || !state.full_results.is_empty());
    let clipboard_blank_lock = resolved.scope_id == "clipboard" && base_query.trim().is_empty();
    let base_results = if can_reuse {
        // Lock in the scope once a seeded/wildcard cache is consumed so the
        // next tab switch recomputes results for its own source set.
        state.full_results_scope = cache_scope.clone();
        state.full_results.clone()
    } else {
        let all_results = if clipboard_blank_lock {
            Vec::new()
        } else {
            let (_, all_results) = search_backend_with_policy(
                &state.backend,
                &state.frecency,
                &state.search_history,
                &state.settings,
                base_query,
                false,
                source_policy,
            );
            all_results
        };
        // Content hits belong to the query text and only stay alive while the
        // active scope can show them (files/content, or explicitly enabled in 全部).
        if state.full_results_query != query_key || !allows_content {
            state.content_hit_count = 0;
            state.content_hits.clear();
        }
        state.full_results = all_results.clone();
        state.full_results_query = query_key.to_owned();
        state.full_results_scope = cache_scope.clone();
        all_results
    };

    let query_blank = query_key.is_empty();
    if resolved.scope_id == "all"
        && (!state.dynamic_plugin_scope_id.is_empty() || state.dynamic_plugin_owner.is_some())
    {
        dynamic_query_fields(state).reset_snapshot();
    }
    // Global inline plugin results only belong to the "全部" view. Locked tabs
    // use the scoped dynamic lane below so entering a tab wakes only that
    // plugin/scope (and leaving it cancels any inline workers).
    let mut inline_results: Vec<SearchResult> = Vec::new();
    if resolved.scope_id != "all" || state.active_tool.is_some() {
        if state.inline_query.is_active() {
            state.dynamic_query_debounce.cancel();
            cancel_inline_batches_for_state(state);
            state.inline_query.reset();
        }
    } else if can_reuse && state.inline_query.is_active() {
        // K2⁗: select/cycle reuse the query's cached global snapshot.
        inline_results = build_inline_results(state);
    } else {
        let inline_text = resolved.effective_query.trim();
        let skip_inline_for_inline_scope =
            resolved.inline_triggered && inline_scope_is_enabled(state, &resolved.scope_id);
        if inline_text.is_empty() || skip_inline_for_inline_scope {
            if state.inline_query.is_active() {
                state.dynamic_query_debounce.cancel();
                cancel_inline_batches_for_state(state);
                state.inline_query.reset();
            }
        } else {
            update_inline_query(state, &resolved.effective_query, dynamic_query_mode);
            inline_results = build_inline_results(state);
        }
    }
    let web_links = if resolved.scope_id == "all"
        && !state
            .settings
            .default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_WEB)
    {
        Vec::new()
    } else {
        scoped_web_links(state, &resolved.effective_query)
    };
    let clipboard_rows = clipboard_scope_rows(state, &resolved.effective_query);
    // K2⁗: rows and counts come from one base snapshot keyed by the query text.
    let (mut filtered, owned_counts) = {
        let base_ctx = ScopeBase {
            state,
            registry: &state.scope_registry,
            local: &base_results,
            inline: &inline_results,
            web_links: &web_links,
            clipboard: &clipboard_rows,
            effective_query: &resolved.effective_query,
            limit: state.settings.results.limit,
        };
        let rows = scope_rows_for(&base_ctx, &resolved.scope_id);
        let counts = state
            .scope_registry
            .scope_ids()
            .into_iter()
            .map(|id| {
                let count = scope_row_count(&base_ctx, &id);
                (id, count)
            })
            .collect::<Vec<_>>();
        (rows, counts)
    };
    let resolved_inline_slot = inline_scope_slot(state, &resolved.scope_id).is_some();

    if resolved.scope_id != "all" && !resolved_inline_slot {
        let dynamic_owner_id = Some(
            state
                .installed_plugins
                .iter()
                .find(|installed| {
                    installed.enabled
                        && installed.package.runtime != plugin_packages::PluginRuntime::Declarative
                        && installed.package.scopes.iter().any(|scope| {
                            format!("{}:{}", installed.package.id, scope.id) == resolved.scope_id
                        })
                })
                .map(|installed| installed.package.id.clone())
                .unwrap_or_default(),
        )
        .filter(|plugin_id| !plugin_id.is_empty());
        let dynamic_owner = dynamic_owner_id.and_then(|plugin_id| {
            let snapshot_current = state
                .dynamic_plugin_owner
                .as_ref()
                .is_some_and(|plugin| plugin.package.id == plugin_id);
            if !snapshot_current {
                state.dynamic_plugin_owner = state
                    .installed_plugins
                    .iter()
                    .find(|installed| installed.package.id == plugin_id)
                    .cloned()
                    .map(Arc::new);
            }
            state.dynamic_plugin_owner.as_ref().map(Arc::clone)
        });
        if let Some(plugin) = dynamic_owner {
            let raw_scope_id = match state
                .scope_registry
                .get(&resolved.scope_id)
                .map(|scope| &scope.provider)
            {
                Some(scopes::ScopeProvider::PluginScoped { scope_id, .. }) => scope_id.clone(),
                _ => resolved.scope_id.clone(),
            };
            // Scoped dynamic results keep their historical "插件" group;
            // only the web-search history scope gets its dedicated group.
            let result_group =
                if inline_result_group(&plugin.package.id, &raw_scope_id) == HISTORY_GROUP {
                    HISTORY_GROUP
                } else {
                    "插件"
                };
            let request = DynamicQueryRequest::new(
                plugin.package.id.clone(),
                resolved.scope_id.clone(),
                raw_scope_id,
                resolved.effective_query.clone(),
            );
            let preflight = dynamic_scope_preflight(
                &plugin.package,
                state.plugin_settings_cache.get(&plugin.package.id),
            );
            if let DynamicScopePreflight::Guidance(missing_required) = preflight {
                // ADR-0047: required settings are missing, so the host shows a
                // guidance row instead of querying, caching, debouncing or
                // starting a worker.
                let _ = dynamic_query_fields(state).cancel_pending();
                state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
                state.dynamic_plugin_query = request.query.clone();
                state.dynamic_plugin_items.clear();
                state.dynamic_plugin_error = None;
                state.plugin_query_generation = state.plugin_query_generation.wrapping_add(1);
                let icon = state.plugin_runtime.icon_for(&plugin.package.id);
                filtered.clear();
                filtered.push(guidance_result_for(
                    plugin.as_ref(),
                    &missing_required,
                    icon,
                ));
            } else {
                let snapshot_matches = state.dynamic_plugin_scope_id == request.resolved_scope_id
                    && state.dynamic_plugin_query == request.query;
                let pending_matches = state
                    .dynamic_query_debounce
                    .pending()
                    .is_some_and(|pending| pending.request == request);
                let cached_items = if snapshot_matches {
                    None
                } else {
                    state
                        .dynamic_query_cache
                        .get(&request.cache_key(), Instant::now())
                };
                let decision = decide_dynamic_query(
                    snapshot_matches,
                    dynamic_query_mode,
                    cached_items.is_some(),
                    pending_matches,
                );
                match decision {
                    DynamicQueryDecision::KeepCurrent => {}
                    DynamicQueryDecision::UseCache => {
                        let _ = dynamic_query_fields(state).cancel_pending();
                        state.dynamic_plugin_scope_id = request.resolved_scope_id;
                        state.dynamic_plugin_query = request.query;
                        state.dynamic_plugin_items = cached_items.unwrap_or_default();
                        state.dynamic_plugin_error = None;
                        state.plugin_query_generation =
                            state.plugin_query_generation.wrapping_add(1);
                    }
                    DynamicQueryDecision::ScheduleDebounce => {
                        state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
                        state.dynamic_plugin_query = request.query.clone();
                        state.dynamic_plugin_items.clear();
                        state.dynamic_plugin_error = None;
                        state.plugin_query_generation =
                            state.plugin_query_generation.wrapping_add(1);
                        state.dynamic_query_debounce.schedule(request);
                    }
                    DynamicQueryDecision::SubmitNow => {
                        let _ = dynamic_query_fields(state).cancel_pending();
                        state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
                        state.dynamic_plugin_query = request.query.clone();
                        state.dynamic_plugin_items.clear();
                        state.dynamic_plugin_error = None;
                        submit_dynamic_plugin_query(
                            state,
                            &plugin,
                            request.raw_scope_id,
                            request.query,
                        );
                    }
                }
                for (idx, item) in state.dynamic_plugin_items.iter().enumerate() {
                    filtered.push(plugin_result_for_item(
                        plugin.as_ref(),
                        item,
                        dynamic_result_id(idx),
                        result_group,
                    ));
                }
            }
        } else if !state.dynamic_plugin_scope_id.is_empty()
            || state.dynamic_plugin_owner.is_some()
            || state.dynamic_query_debounce.pending().is_some()
        {
            dynamic_query_fields(state).reset_snapshot();
        }
    }

    // Attach decoded ZIP `assets/icon.png` rasters to matching plugin results.
    for res in &mut filtered {
        if res.item.icon.is_none()
            && let Some(pid) = res.plugin_id.as_deref()
            && let Some(icon) = state.plugin_runtime.icon_for(pid)
        {
            res.item.icon = Some(icon);
        }
    }

    // K2⁗: the counts snapshot keyed by this query text drives the chip bar;
    // every scope's count is the row count that selecting that scope shows.
    let count_overrides: Vec<(&str, usize)> = owned_counts
        .iter()
        .map(|(id, count)| (id.as_str(), *count))
        .collect();
    let scope_view = scopes::ScopeView::compute(
        &state.scope_registry,
        &state.settings,
        &[],
        &count_overrides,
        &resolved.scope_id,
        query_blank,
    );

    if scope_view.active_changed {
        state.active_scope_id = scope_view.active_scope_id.clone();
        state.status_hint =
            active_fallback_status(&state.scope_registry, &scope_view.active_scope_id);
        if allow_fallback && scope_view.active_scope_id != resolved.scope_id {
            let fallback = scopes::ResolvedQuery {
                scope_id: scope_view.active_scope_id.clone(),
                effective_query: resolved.effective_query.clone(),
                inline_triggered: resolved.inline_triggered,
            };
            let fallback_home = raw_query.trim().is_empty() && fallback.scope_id == "all";
            return compute_scoped_view_inner(
                state,
                raw_query,
                &fallback,
                fallback_home,
                reuse_cached_base,
                dynamic_query_mode,
                false,
            );
        }
    }
    write_scope_view(state, &scope_view);
    let scope_desc = state.scope_registry.get(&scope_view.active_scope_id);
    let active_label = if scope_view.active_scope_id != "all" {
        state
            .scope_registry
            .display_label(&scope_view.active_scope_id)
    } else {
        String::new()
    };
    let scope_placeholder = scope_desc
        .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
        .to_owned();
    filtered.truncate(state.settings.results.limit);
    let active_tool = state.active_tool.is_some();
    let (rows, more_scopes, source_hints) = assemble_scoped_rows(
        &filtered,
        &state.settings,
        &state.scope_registry,
        resolved,
        active_tool,
        raw_query,
    );
    state.more_scopes = more_scopes;
    state.source_hints = source_hints;
    (
        rows,
        filtered,
        scope_view.primary,
        scope_view.sub,
        active_label,
        scope_placeholder,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeSelectionPlan {
    pub target_scope_id: String,
    pub replaced_query: bool,
    pub updated_query: String,
    pub needle: String,
}

pub fn plan_scope_selection(
    registry: &scopes::ScopeRegistry,
    active_scope_id: &str,
    query: &str,
    scope_key: &str,
) -> ScopeSelectionPlan {
    let target_scope_id = registry.normalize_scope_id(scope_key);
    let resolved = registry.parse_scoped_query(query, active_scope_id);
    // K7″: picking the 剪贴板 scope while the box only holds a clipboard
    // keyword clears the box, so the keyword never becomes a filter term and
    // the direct history listing stays intact (and typing continues cleanly).
    let clipboard_keyword =
        target_scope_id == "clipboard" && crate::commands::is_clipboard_keyword(query.trim());
    let replaced_query = resolved.inline_triggered || clipboard_keyword;
    let updated_query = if clipboard_keyword {
        String::new()
    } else if resolved.inline_triggered {
        resolved.effective_query
    } else {
        query.to_owned()
    };
    let needle = updated_query.trim().to_owned();
    ScopeSelectionPlan {
        target_scope_id,
        replaced_query,
        updated_query,
        needle,
    }
}

pub fn scope_needs_content_scan(scope_id: &str) -> bool {
    scope_id == "files" || scope_id == "files:content"
}

/// View-level result of entering the explicit content-search query view.
pub struct ExplicitContentPlan {
    pub needle: String,
    pub next_generation: u64,
    pub cancel_flag: Arc<AtomicBool>,
    pub should_spawn_worker: bool,
    pub rows: Vec<LauncherItem>,
    pub selected_key: Option<u64>,
    pub primary_chips: Vec<pipit_protocol::view::SearchScopeChipItem>,
    pub sub_chips: Vec<pipit_protocol::view::SearchScopeChipItem>,
    pub active_label: String,
    pub scope_placeholder: String,
    pub too_short: bool,
}

/// Prepare kernel state for an explicit `content:` query and return the
/// placeholder view snapshot plus the worker spawn parameters. The shell owns
/// the debounce timer and worker handle.
pub fn prepare_explicit_content_search(
    state: &mut KernelState,
    needle: String,
) -> ExplicitContentPlan {
    // Leaving for the content-search view must drop any pending dynamic
    // debounce and snapshot so an old timer cannot fire a stale dynamic query
    // while the content view is showing.
    let mut fields = dynamic_query_fields(state);
    fields.reset_snapshot();
    fields.reset_inline();
    let next_generation = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
    let cancel_flag = Arc::new(AtomicBool::new(false));
    state.content_cancel = Arc::clone(&cancel_flag);
    state.content_hit_count = 0;
    state.content_hits.clear();
    let content_scope = "files:content";
    let content_policy =
        catalog_source_policy_for_scope(&state.scope_registry, &state.settings, content_scope);
    if state.full_results_query != needle || state.full_results_scope != content_scope {
        let (_, base_results) = search_backend_with_policy(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            &needle,
            false,
            content_policy,
        );
        state.full_results = base_results;
        state.full_results_query = needle.clone();
        state.full_results_scope = content_scope.to_owned();
    }
    let placeholder = content_search_placeholder(&needle);
    let rows = vec![placeholder.item.clone()];
    let selected_key = Some(placeholder.item.id);
    state.selected_key = selected_key;
    state.current_results = vec![placeholder];
    state.more_scopes.clear();
    state.source_hints.clear();
    // K2: the content view uses the same query-scoped base snapshot as the
    // main search (inline + local + content, web links, clipboard), so chip
    // counts and rows stay in sync with the rest of the tab bar.
    let inline_results = build_inline_results(state);
    let web_links = scoped_web_links(state, &needle);
    let clipboard_rows = clipboard_scope_rows(state, &needle);
    let query_blank = needle.trim().is_empty();
    let owned_counts: Vec<(String, usize)> = {
        let base_ctx = ScopeBase {
            state,
            registry: &state.scope_registry,
            local: &state.full_results,
            inline: &inline_results,
            web_links: &web_links,
            clipboard: &clipboard_rows,
            effective_query: &needle,
            limit: state.settings.results.limit,
        };
        state
            .scope_registry
            .scope_ids()
            .into_iter()
            .map(|id| {
                let count = scope_row_count(&base_ctx, &id);
                (id, count)
            })
            .collect()
    };
    let count_overrides: Vec<(&str, usize)> = owned_counts
        .iter()
        .map(|(id, count)| (id.as_str(), *count))
        .collect();
    let scope_view = scopes::ScopeView::compute(
        &state.scope_registry,
        &state.settings,
        &[],
        &count_overrides,
        "files:content",
        query_blank,
    );
    if scope_view.active_changed {
        state.active_scope_id = scope_view.active_scope_id.clone();
        state.status_hint =
            active_fallback_status(&state.scope_registry, &scope_view.active_scope_id);
    }
    write_scope_view(state, &scope_view);
    let scope_placeholder = state
        .scope_registry
        .get(&scope_view.active_scope_id)
        .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
        .to_owned();
    let active_label = if scope_view.active_scope_id != "all" {
        state
            .scope_registry
            .display_label(&scope_view.active_scope_id)
    } else {
        String::new()
    };
    let too_short = needle.chars().count() < 2;
    let should_spawn_worker = !too_short && state.settings.plugins.files;
    ExplicitContentPlan {
        needle,
        next_generation,
        cancel_flag,
        should_spawn_worker,
        rows,
        selected_key,
        primary_chips: scope_view.primary,
        sub_chips: scope_view.sub,
        active_label,
        scope_placeholder,
        too_short,
    }
}

/// Result of merging completed content-search hits into the current view.
pub struct ContentHitsPlan {
    pub rows: Vec<LauncherItem>,
    pub selected_key: Option<u64>,
    pub status: String,
    pub primary_chips: Vec<pipit_protocol::view::SearchScopeChipItem>,
    pub sub_chips: Vec<pipit_protocol::view::SearchScopeChipItem>,
    pub active_label: String,
    pub scope_placeholder: String,
    pub had_action_panel: bool,
}

/// Merge content-search hits into kernel state and return the row/chip
/// snapshot for the shell to apply to the view. Returns `None` when the
/// current query is neither explicit content search nor a files/content scope.
pub fn apply_content_hits(
    state: &mut KernelState,
    hits: Vec<pipit_protocol::view::ContentHit>,
) -> Option<ContentHitsPlan> {
    let query = state.query.clone();
    let resolved = state
        .scope_registry
        .parse_scoped_query(&query, &state.active_scope_id);
    let explicit_content = crate::content_search::parse_content_query(&query).map(str::to_owned);
    let global_needle = state
        .scope_registry
        .parse_scoped_query(&query, "all")
        .effective_query;
    let implicit_allowed = scope_allows_implicit_content_scan(
        &state.scope_registry,
        &state.settings,
        &resolved.scope_id,
    );
    if explicit_content.is_none() && !implicit_allowed {
        return None;
    }
    let active_scope_id = if explicit_content.is_some() {
        "files:content"
    } else {
        resolved.scope_id.as_str()
    };
    let hit_count = hits.len();
    let content_results = hits
        .into_iter()
        .map(|hit| {
            let path_buf = std::path::PathBuf::from(&hit.path);
            SearchResult {
                item: LauncherItem {
                    id: hit.id,
                    title: hit.name,
                    subtitle: format!("第 {} 行 · {}", hit.line_number, hit.snippet),
                    description: format!("{}（第 {} 行）", hit.path, hit.line_number),
                    group: "文件内容".to_owned(),
                    icon_text: "文".to_owned(),
                    icon_kind: "content".to_owned(),
                    accent: 2,
                    shortcut: "打开".to_owned(),
                    icon: None,
                    is_header: false,
                },
                action: Action::OpenPath(path_buf),
                plugin_id: None,
                telemetry_id: None,
                secondary_actions: Vec::new(),
            }
        })
        .collect::<Vec<_>>();
    state.content_hit_count = hit_count;
    let had_action_panel = super::actions::clear_action_panel(state);
    state.content_hits = content_results.clone();
    let needle = explicit_content.clone().unwrap_or(global_needle);
    // Content hits land in the same query-scoped base snapshot as the main
    // search. Only the global 全部 view maintains inline plugin slots; locked
    // tabs use their scoped dynamic query lane instead.
    if state.active_tool.is_none() && resolved.scope_id == "all" && !needle.trim().is_empty() {
        update_inline_query(state, &needle, DynamicQueryMode::Immediate);
    }
    let inline_results = build_inline_results(state);
    let web_links = if resolved.scope_id == "all"
        && !state
            .settings
            .default_search_enabled(settings::DEFAULT_SEARCH_SOURCE_WEB)
    {
        Vec::new()
    } else {
        scoped_web_links(state, &needle)
    };
    let clipboard_rows = clipboard_scope_rows(state, &needle);
    let (owned_counts, snapshot_rows): (Vec<(String, usize)>, Vec<SearchResult>) = {
        let base_ctx = ScopeBase {
            state,
            registry: &state.scope_registry,
            local: &state.full_results,
            inline: &inline_results,
            web_links: &web_links,
            clipboard: &clipboard_rows,
            effective_query: &needle,
            limit: state.settings.results.limit,
        };
        let counts = state
            .scope_registry
            .scope_ids()
            .into_iter()
            .map(|id| {
                let count = scope_row_count(&base_ctx, &id);
                (id, count)
            })
            .collect();
        let rows = scope_rows_for(&base_ctx, active_scope_id);
        (counts, rows)
    };
    let count_overrides: Vec<(&str, usize)> = owned_counts
        .iter()
        .map(|(id, count)| (id.as_str(), *count))
        .collect();
    let scope_view = scopes::ScopeView::compute(
        &state.scope_registry,
        &state.settings,
        &[],
        &count_overrides,
        active_scope_id,
        query.trim().is_empty(),
    );
    if scope_view.active_changed {
        state.active_scope_id = scope_view.active_scope_id.clone();
        state.status_hint =
            active_fallback_status(&state.scope_registry, &scope_view.active_scope_id);
    }
    write_scope_view(state, &scope_view);
    let scope_placeholder = state
        .scope_registry
        .get(&scope_view.active_scope_id)
        .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
        .to_owned();
    let active_label = if explicit_content.is_some() || scope_view.active_scope_id != "all" {
        state
            .scope_registry
            .display_label(&scope_view.active_scope_id)
    } else {
        String::new()
    };
    let primary_chips = scope_view.primary;
    let sub_chips = scope_view.sub;
    if explicit_content.is_some() && content_results.is_empty() {
        let item = LauncherItem {
            id: u64::MAX - 61,
            title: "未找到匹配的文本内容".to_owned(),
            subtitle: "仅扫描常用及自定义目录中的文本/代码文件（≤512 KiB）".to_owned(),
            description: String::new(),
            group: "文件内容".to_owned(),
            icon_text: "文".to_owned(),
            icon_kind: "content".to_owned(),
            accent: 2,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        };
        let placeholder = SearchResult {
            item: item.clone(),
            action: Action::OpenSearchFoldersFile,
            plugin_id: None,
            telemetry_id: None,
            secondary_actions: Vec::new(),
        };
        state.current_results = vec![placeholder];
        state.more_scopes.clear();
        state.source_hints.clear();
        state.selected_key = Some(item.id);
        Some(ContentHitsPlan {
            rows: vec![item],
            selected_key: Some(u64::MAX - 61),
            status: "文件内容搜索 · 0 条匹配".to_owned(),
            primary_chips,
            sub_chips,
            active_label,
            scope_placeholder,
            had_action_panel,
        })
    } else {
        let mut merged = snapshot_rows;
        merged.truncate(state.settings.results.limit);
        let (rows, more_scopes) = rows_for_search_results(
            &merged,
            &state.settings,
            &state.scope_registry,
            active_scope_id,
            "",
        );
        let selected = first_selectable_key(&rows);
        let merged_len = merged.len();
        state.current_results = merged;
        state.more_scopes = more_scopes;
        state.source_hints.clear();
        state.selected_key = selected;
        let status = if explicit_content.is_some() {
            format!("文件内容搜索 · 找到 {hit_count} 个文件")
        } else {
            format!("文件搜索 · 共 {merged_len} 项（含 {hit_count} 个内容匹配）")
        };
        Some(ContentHitsPlan {
            rows,
            selected_key: selected,
            status,
            primary_chips,
            sub_chips,
            active_label,
            scope_placeholder,
            had_action_panel,
        })
    }
}

#[cfg(test)]
#[path = "tests/query.rs"]
mod tests;
