//! Dynamic plugin query session, detail mapping and plugin page helpers.
//!
//! Pure domain code: accepts/caches plugin query results, invalidates stale
//! generations, maps declarative details/actions onto host view-model values
//! and resolves plugin scope routes. No Slint or platform handles are used.

use std::{collections::HashMap, sync::Arc, time::Instant};

use pipit_protocol::detail::{DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction};
use pipit_protocol::rpc::DynamicPluginItem;
use pipit_protocol::view::{
    LauncherItem, LauncherPage, LauncherPageBlock, PLUGIN_DYNAMIC_DETAIL_PAGE_KIND, PageActionItem,
};

use crate::commands::{Action, SearchResult};
use crate::dynamic_query::{
    DynamicQueryCache, DynamicQueryCacheKey, DynamicQueryDebounce, DynamicQueryRequest,
    PendingDynamicQuery,
};
use crate::plugin_packages;
use crate::scopes;

use super::navigation::GUIDANCE_RESULT_ID;
use super::state::{ActivePage, KernelState};

pub struct PluginQueryResponse {
    pub query: String,
    pub items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    pub error: Option<String>,
}

pub fn accept_plugin_query_result(
    current_request_id: u64,
    request_id: u64,
    cached_query: &mut String,
    cached_items: &mut Vec<pipit_protocol::rpc::DynamicPluginItem>,
    cached_error: &mut Option<String>,
    response: PluginQueryResponse,
) -> bool {
    if current_request_id != request_id {
        return false;
    }
    *cached_query = response.query;
    *cached_items = response.items;
    *cached_error = response.error;
    true
}

pub struct PluginQueryAcceptContext<'a> {
    pub current_generation: u64,
    pub request_id: u64,
    pub owner_matches: bool,
    pub current_resolved_scope_id: &'a str,
    pub event_plugin_id: &'a str,
    pub event_raw_scope_id: &'a str,
    pub event_query: &'a str,
    pub event_items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    pub event_error: Option<String>,
}

/// Accepts a `PluginQueryFinished` event and writes successful results that
/// belong to the current dynamic snapshot into the session cache.
pub fn accept_and_cache_plugin_query(
    cache: &mut DynamicQueryCache,
    cached_query: &mut String,
    cached_items: &mut Vec<pipit_protocol::rpc::DynamicPluginItem>,
    cached_error: &mut Option<String>,
    context: PluginQueryAcceptContext<'_>,
    now: Instant,
) -> bool {
    let expected_scope_id = format!("{}:{}", context.event_plugin_id, context.event_raw_scope_id);
    let matches_current = context.owner_matches
        && context.current_resolved_scope_id == expected_scope_id
        && cached_query == context.event_query;
    let accepted = accept_plugin_query_result(
        context.current_generation,
        context.request_id,
        cached_query,
        cached_items,
        cached_error,
        PluginQueryResponse {
            query: context.event_query.to_owned(),
            items: context.event_items,
            error: context.event_error,
        },
    );
    if accepted && cached_error.is_none() && matches_current {
        cache.insert(
            DynamicQueryCacheKey::new(
                context.event_plugin_id.to_owned(),
                context.event_raw_scope_id.to_owned(),
                context.event_query.to_owned(),
            ),
            cached_items.clone(),
            now,
        );
    }
    accepted
}

/// Disjoint mutable view of the dynamic query fields of [`KernelState`], so
/// the cleanup paths can be shared and unit-tested without a Slint window.
/// Slint timer stopping is owned by the shell layer.
pub struct DynamicQueryFieldsMut<'a> {
    pub owner: &'a mut Option<Arc<plugin_packages::InstalledPlugin>>,
    pub resolved_scope_id: &'a mut String,
    pub query: &'a mut String,
    pub items: &'a mut Vec<DynamicPluginItem>,
    pub error: &'a mut Option<String>,
    pub generation: &'a mut u64,
    pub debounce: &'a mut DynamicQueryDebounce,
    pub cache: &'a mut DynamicQueryCache,
}

pub fn dynamic_query_fields(state: &mut KernelState) -> DynamicQueryFieldsMut<'_> {
    DynamicQueryFieldsMut {
        owner: &mut state.dynamic_plugin_owner,
        resolved_scope_id: &mut state.dynamic_plugin_scope_id,
        query: &mut state.dynamic_plugin_query,
        items: &mut state.dynamic_plugin_items,
        error: &mut state.dynamic_plugin_error,
        generation: &mut state.plugin_query_generation,
        debounce: &mut state.dynamic_query_debounce,
        cache: &mut state.dynamic_query_cache,
    }
}

impl DynamicQueryFieldsMut<'_> {
    /// Cancels a pending debounce, returning it when one was scheduled. The
    /// shell stops its Slint timer when this returns `Some`.
    pub fn cancel_pending(&mut self) -> Option<PendingDynamicQuery> {
        self.debounce.cancel()
    }

    /// Clears the current dynamic snapshot and invalidates in-flight results
    /// while keeping the session cache (used when leaving a dynamic scope).
    /// The shell stops its Slint timer around this call.
    pub fn reset_snapshot(&mut self) {
        self.debounce.cancel();
        *self.owner = None;
        *self.generation = (*self.generation).wrapping_add(1);
        self.resolved_scope_id.clear();
        self.query.clear();
        self.items.clear();
        *self.error = None;
    }

    /// Clears the dynamic snapshot, pending debounce and session cache.
    pub fn clear_session(&mut self) {
        self.cache.clear();
        self.reset_snapshot();
    }

    /// Prepares an explicit retry for `request`: removes the cached entry so
    /// the next submit cannot reuse a stale result, cancels any pending
    /// debounce, clears the visible snapshot and invalidates in-flight
    /// responses. The caller submits the query immediately afterwards.
    pub fn prepare_retry(&mut self, request: &DynamicQueryRequest) {
        self.cache.remove(&request.cache_key());
        self.cancel_pending();
        *self.resolved_scope_id = request.resolved_scope_id.clone();
        *self.query = request.query.clone();
        self.items.clear();
        *self.error = None;
        *self.generation = (*self.generation).wrapping_add(1);
    }
}

pub fn submit_dynamic_plugin_query(
    state: &mut KernelState,
    plugin: &Arc<plugin_packages::InstalledPlugin>,
    raw_scope_id: String,
    query: String,
) {
    let request_id = state.plugin_service.query(
        Arc::clone(plugin),
        state.plugin_settings_cache.clone(),
        raw_scope_id,
        query,
        20,
    );
    // Request ids are allocated monotonically by `plugin_service.query`, so
    // assigning the new id invalidates every older in-flight response.
    state.plugin_query_generation = request_id;
}

pub fn fire_dynamic_query_debounce(state: &mut KernelState, token: u64) {
    let Some(pending) = state.dynamic_query_debounce.pending().cloned() else {
        return;
    };
    if state.dynamic_plugin_scope_id != pending.request.resolved_scope_id
        || state.dynamic_plugin_query != pending.request.query
    {
        return;
    }
    let Some(request) = state
        .dynamic_query_debounce
        .take_if_current(token, &pending.request)
    else {
        return;
    };
    let Some(plugin) = state
        .dynamic_plugin_owner
        .as_ref()
        .filter(|plugin| plugin.package.id == request.plugin_id)
        .map(Arc::clone)
    else {
        return;
    };
    submit_dynamic_plugin_query(state, &plugin, request.raw_scope_id, request.query);
}

/// Maps one validated dynamic action spec onto a host `Action`, enforcing the
/// ADR-0047 per-kind checks before anything executes. Unknown kinds and
/// invalid payloads are rejected instead of falling back to copy.
pub fn map_dynamic_action_spec(
    package: &plugin_packages::PluginPackage,
    spec: &DynamicActionSpec,
) -> Result<Action, String> {
    match spec.action_kind.as_str() {
        "copy_text" => Ok(Action::CopyText(spec.action_value.clone())),
        "open_url" => {
            if pipit_protocol::plugin::is_safe_http_url(&spec.action_value) {
                Ok(Action::OpenUri(spec.action_value.clone()))
            } else {
                Err("open_url 只允许安全的 http/https 地址".to_owned())
            }
        }
        "notify" => Ok(Action::Notify {
            title: package.name.clone(),
            body: spec.action_value.clone(),
        }),
        "enter_scope" => {
            let raw = spec.action_value.as_str();
            let valid_raw =
                !raw.trim().is_empty() && raw.len() <= 48 && !raw.chars().any(char::is_control);
            if valid_raw && package.scopes.iter().any(|scope| scope.id == raw) {
                Ok(Action::DynamicEnterScope {
                    plugin_id: package.id.clone(),
                    scope_id: raw.to_owned(),
                })
            } else {
                Err("enter_scope 必须指向同一插件声明的 scope".to_owned())
            }
        }
        "retry_query" => Ok(Action::DynamicRetryQuery {
            plugin_id: package.id.clone(),
        }),
        "open_plugin_settings" => Ok(Action::OpenPluginSettings {
            plugin_id: package.id.clone(),
        }),
        "plugin_command" => {
            let command_id = spec.action_value.as_str();
            let runtime_ok = matches!(
                package.runtime,
                plugin_packages::PluginRuntime::Wasm | plugin_packages::PluginRuntime::Native
            );
            let declared = package
                .commands
                .iter()
                .any(|command| command.id == command_id);
            if runtime_ok && declared && !command_id.trim().is_empty() {
                Ok(Action::PluginCommand {
                    plugin_id: package.id.clone(),
                    command_id: command_id.to_owned(),
                    argument: spec.action_argument.clone(),
                })
            } else {
                Err("plugin_command 必须指向该插件声明的命令".to_owned())
            }
        }
        other => Err(format!("不支持的动态动作类型 `{other}`")),
    }
}

/// Maps a dynamic query result item's primary `action_kind` onto a host
/// [`Action`].
///
/// V5+ manifests must use an explicitly supported kind and a safe `open_url`
/// payload; anything else is rejected with an error. V4 and older manifests
/// keep the legacy fallback of copying `action_value` for unknown kinds or
/// unsafe URLs.
pub fn map_dynamic_item_action(
    package: &plugin_packages::PluginPackage,
    item: &pipit_protocol::rpc::DynamicPluginItem,
) -> Result<Action, String> {
    let legacy_fallback = package.manifest_version < 5;
    match item.action_kind.as_str() {
        "copy_text" => Ok(Action::CopyText(item.action_value.clone())),
        "open_url" => {
            if pipit_protocol::plugin::is_safe_http_url(&item.action_value) {
                Ok(Action::OpenUri(item.action_value.clone()))
            } else if legacy_fallback {
                Ok(Action::CopyText(item.action_value.clone()))
            } else {
                Err("open_url 只允许安全的 http/https 地址".to_owned())
            }
        }
        "fill_query" => Ok(Action::FillQuery(item.action_value.clone())),
        "notify" => Ok(Action::Notify {
            title: package.name.clone(),
            body: item.action_value.clone(),
        }),
        "plugin_command" => Ok(Action::PluginCommand {
            plugin_id: package.id.clone(),
            command_id: item.action_value.clone(),
            argument: item.action_argument.clone(),
        }),
        _ if legacy_fallback => Ok(Action::CopyText(item.action_value.clone())),
        other => Err(format!("不支持的动态动作类型 `{other}`")),
    }
}

pub fn map_dynamic_secondary_actions(
    package: &plugin_packages::PluginPackage,
    item: &pipit_protocol::rpc::DynamicPluginItem,
) -> Vec<(String, Action)> {
    item.secondary_actions
        .iter()
        .filter_map(|spec| {
            map_dynamic_action_spec(package, spec)
                .ok()
                .map(|action| (spec.label.clone(), action))
        })
        .take(pipit_protocol::detail::MAX_DYNAMIC_SECONDARY_ACTIONS)
        .collect()
}

/// Labels of required settings whose effective value is missing or blank.
/// Only labels/keys are returned; values (including secrets) never appear.
pub fn missing_required_settings(
    package: &plugin_packages::PluginPackage,
    settings: Option<&HashMap<String, String>>,
) -> Vec<String> {
    package
        .settings
        .iter()
        .filter(|spec| spec.required)
        .filter(|spec| {
            settings
                .and_then(|values| values.get(&spec.key))
                .is_none_or(|value| value.trim().is_empty())
        })
        .map(|spec| {
            let label = spec.label.trim();
            if label.is_empty() {
                spec.key.clone()
            } else {
                label.to_owned()
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DynamicScopePreflight {
    Guidance(Vec<String>),
    Query,
}

/// Preflight for entering a dynamic plugin scope. Missing required settings
/// short-circuit before any cache lookup, debounce scheduling or plugin query.
pub fn dynamic_scope_preflight(
    package: &plugin_packages::PluginPackage,
    settings: Option<&HashMap<String, String>>,
) -> DynamicScopePreflight {
    let missing = missing_required_settings(package, settings);
    if missing.is_empty() {
        DynamicScopePreflight::Query
    } else {
        DynamicScopePreflight::Guidance(missing)
    }
}

pub fn guidance_result_for(
    plugin: &plugin_packages::InstalledPlugin,
    missing_labels: &[String],
    icon: Option<pipit_protocol::IconImage>,
) -> SearchResult {
    let (icon_kind, icon_text, accent) = plugin_packages::plugin_visual(&plugin.package);
    SearchResult {
        item: LauncherItem {
            id: GUIDANCE_RESULT_ID,
            title: format!(
                "「{}」需要配置：{}",
                plugin.package.name,
                missing_labels.join(" / ")
            ),
            subtitle: format!("前往 设置 → 插件 → {} 填写", plugin.package.name),
            description: String::new(),
            group: "插件".to_owned(),
            icon_text,
            icon_kind,
            accent,
            shortcut: "Enter".to_owned(),
            is_header: false,
            icon,
        },
        action: Action::OpenPluginSettings {
            plugin_id: plugin.package.id.clone(),
        },
        plugin_id: Some(plugin.package.id.clone()),
        telemetry_id: Some(plugin.package.id.clone()),
        secondary_actions: Vec::new(),
    }
}

pub fn current_dynamic_plugin_id(state: &KernelState) -> Option<String> {
    let scope_id = state.active_scope_id.as_str();
    match &state.scope_registry.get(scope_id)?.provider {
        scopes::ScopeProvider::PluginScoped { plugin_id, .. } => state
            .installed_plugins
            .iter()
            .any(|installed| installed.enabled && installed.package.id == *plugin_id)
            .then(|| plugin_id.clone()),
        _ => None,
    }
}

pub fn current_dynamic_request(
    state: &KernelState,
) -> Option<(Arc<plugin_packages::InstalledPlugin>, DynamicQueryRequest)> {
    let scope_id = state.active_scope_id.clone();
    let (plugin_id, raw_scope_id) = match &state.scope_registry.get(&scope_id)?.provider {
        scopes::ScopeProvider::PluginScoped {
            plugin_id,
            scope_id,
            ..
        } => (plugin_id.clone(), scope_id.clone()),
        _ => return None,
    };
    let plugin = state
        .installed_plugins
        .iter()
        .find(|installed| installed.enabled && installed.package.id == plugin_id)?
        .clone();
    if !state
        .dynamic_plugin_owner
        .as_ref()
        .is_some_and(|owner| owner.package.id == plugin_id)
    {
        return None;
    }
    let resolved = state
        .scope_registry
        .parse_scoped_query(&state.query, &scope_id);
    if resolved.scope_id != scope_id {
        return None;
    }
    let request =
        DynamicQueryRequest::new(plugin_id, scope_id, raw_scope_id, resolved.effective_query);
    if state.dynamic_plugin_scope_id != request.resolved_scope_id
        || state.dynamic_plugin_query != request.query
    {
        return None;
    }
    Some((Arc::new(plugin), request))
}

pub fn prepare_dynamic_retry(
    state: &mut KernelState,
) -> Option<(Arc<plugin_packages::InstalledPlugin>, DynamicQueryRequest)> {
    let (plugin, request) = current_dynamic_request(state)?;
    dynamic_query_fields(state).prepare_retry(&request);
    Some((plugin, request))
}

pub fn launcher_page_block(kind: &str) -> LauncherPageBlock {
    LauncherPageBlock {
        kind: kind.to_owned(),
        label: String::new(),
        title: String::new(),
        text: String::new(),
        tone: String::new(),
        copyable: false,
        items: Vec::new(),
    }
}

pub fn page_block_for_detail_block(block: &DetailBlock) -> LauncherPageBlock {
    match block {
        DetailBlock::Heading { text } => {
            let mut item = launcher_page_block("heading");
            item.text = text.clone();
            item
        }
        DetailBlock::Paragraph { text } => {
            let mut item = launcher_page_block("paragraph");
            item.text = text.clone();
            item
        }
        DetailBlock::KeyValue {
            key,
            value,
            copyable,
        } => {
            let mut item = launcher_page_block("key_value");
            item.label = key.clone();
            item.text = value.clone();
            item.copyable = *copyable;
            item
        }
        DetailBlock::List { title, items } => {
            let mut item = launcher_page_block("list");
            item.title = title.clone().unwrap_or_default();
            item.items = items.clone();
            item
        }
        DetailBlock::Copyable { label, text } => {
            let mut item = launcher_page_block("copyable");
            item.label = label.clone();
            item.text = text.clone();
            item.copyable = true;
            item
        }
        DetailBlock::Notice { tone, text } => {
            let mut item = launcher_page_block("notice");
            item.tone = tone.as_str().to_owned();
            item.text = text.clone();
            item
        }
    }
}

pub fn detail_action_key(index: usize) -> String {
    format!("detail-action-{index}")
}

pub fn detail_action_index(key: &str) -> Option<usize> {
    key.strip_prefix("detail-action-")?.parse::<usize>().ok()
}

pub fn dynamic_detail_page(
    plugin_name: &str,
    scope_label: &str,
    detail: &DynamicDetail,
    actions: &[DynamicDetailAction],
    status: &str,
) -> LauncherPage {
    let title = if detail.title.trim().is_empty() {
        if !scope_label.trim().is_empty() {
            scope_label.to_owned()
        } else {
            plugin_name.to_owned()
        }
    } else {
        detail.title.clone()
    };
    let subtitle = if detail.subtitle.trim().is_empty() {
        plugin_name.to_owned()
    } else {
        detail.subtitle.clone()
    };
    let blocks = detail
        .blocks
        .iter()
        .map(page_block_for_detail_block)
        .collect();
    let page_actions: Vec<PageActionItem> = actions
        .iter()
        .enumerate()
        .map(|(index, action)| PageActionItem {
            key: detail_action_key(index),
            label: action.spec.label.clone(),
            primary: action.primary,
            danger: false,
            align_right: false,
        })
        .collect();
    let primary_key = actions
        .iter()
        .position(|action| action.primary)
        .map(detail_action_key)
        .unwrap_or_default();
    LauncherPage {
        kind: PLUGIN_DYNAMIC_DETAIL_PAGE_KIND.to_owned(),
        title,
        subtitle,
        status: status.to_owned(),
        primary_key,
        actions: page_actions,
        blocks,
        ..LauncherPage::default()
    }
}

pub fn detail_copyable_block(detail: &DynamicDetail, index: usize) -> Option<(&str, &str)> {
    match detail.blocks.get(index)? {
        DetailBlock::Copyable { label, text } => Some((label.as_str(), text.as_str())),
        _ => None,
    }
}

pub fn plugin_settings_route_allowed(
    current_plugin_id: Option<&str>,
    installed: &[plugin_packages::InstalledPlugin],
    plugin_id: &str,
) -> bool {
    current_plugin_id == Some(plugin_id)
        && installed
            .iter()
            .any(|plugin| plugin.enabled && plugin.package.id == plugin_id)
}

pub fn dynamic_enter_scope_target(
    current_plugin_id: Option<&str>,
    installed: &[plugin_packages::InstalledPlugin],
    registry: &scopes::ScopeRegistry,
    plugin_id: &str,
    raw_scope_id: &str,
) -> Result<String, &'static str> {
    if current_plugin_id != Some(plugin_id) {
        return Err("只能进入当前插件的作用域");
    }
    let declared = installed.iter().any(|plugin| {
        plugin.enabled
            && plugin.package.id == plugin_id
            && plugin
                .package
                .scopes
                .iter()
                .any(|scope| scope.id == raw_scope_id)
    });
    let full = format!("{plugin_id}:{raw_scope_id}");
    if !declared || registry.get(&full).is_none() {
        return Err("该插件未声明目标作用域");
    }
    Ok(full)
}

pub fn page_closes_on_plugin_reload(active_page: &Option<ActivePage>) -> bool {
    matches!(active_page, Some(ActivePage::DynamicDetail { .. }))
}

pub fn restore_selection_after_page_close(
    active_page: &Option<ActivePage>,
    selected_key: &mut Option<u64>,
) {
    if let Some(ActivePage::DynamicDetail { result_key, .. }) = active_page {
        *selected_key = Some(*result_key);
    }
}

#[cfg(test)]
#[path = "tests/plugins.rs"]
mod tests;
