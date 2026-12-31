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
    DynamicQueryCache, DynamicQueryCacheKey, DynamicQueryDebounce, DynamicQueryMode,
    DynamicQueryRequest, InlineQuerySlot, InlineQueryState, MAX_INLINE_QUERY_SLOTS,
    MIN_INLINE_QUERY_CHARS, PendingDynamicQuery,
};
use crate::plugin_packages;
use crate::plugin_runtime;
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
    pub inline: &'a mut InlineQueryState,
    pub plugin_service: &'a plugin_runtime::PluginServiceHandle,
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
        inline: &mut state.inline_query,
        plugin_service: &state.plugin_service,
    }
}

/// Cancels any in-flight inline lane batches whose slots still carry a
/// request id, so resetting or superseding the inline session does not leave
/// workers running queries nobody will accept.
fn cancel_inline_batch_requests(
    inline: &InlineQueryState,
    service: &plugin_runtime::PluginServiceHandle,
) {
    let mut plugin_ids: Vec<String> = inline
        .slots
        .iter()
        .filter(|slot| slot.request_id.is_some())
        .map(|slot| slot.request.plugin_id.clone())
        .collect();
    plugin_ids.sort();
    plugin_ids.dedup();
    if !plugin_ids.is_empty() {
        service.cancel_inline_batches(&plugin_ids);
    }
}

/// Cancels in-flight inline batches for the current kernel inline session.
/// Used by direct `inline_query.reset()` call sites outside the fields view.
pub(crate) fn cancel_inline_batches_for_state(state: &mut KernelState) {
    cancel_inline_batch_requests(&state.inline_query, &state.plugin_service);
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

    /// Clears the inline-query slots, cancels any pending debounce and cancels
    /// in-flight inline lane batches for those slots.
    pub fn reset_inline(&mut self) {
        self.debounce.cancel();
        cancel_inline_batch_requests(self.inline, self.plugin_service);
        self.inline.reset();
    }

    /// Clears the dynamic snapshot, pending debounce and session cache.
    pub fn clear_session(&mut self) {
        self.cache.clear();
        self.reset_snapshot();
        self.reset_inline();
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
    let scoped_matches = state.dynamic_plugin_scope_id == pending.request.resolved_scope_id
        && state.dynamic_plugin_query == pending.request.query;
    if scoped_matches {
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
        return;
    }
    let inline_matches = state.inline_query.query == pending.request.query
        && state.inline_query.slots.iter().any(|slot| {
            slot.request == pending.request && !slot.complete && slot.request_id.is_none()
        });
    if inline_matches
        && state
            .dynamic_query_debounce
            .take_if_current(token, &pending.request)
            .is_some()
    {
        submit_inline_pending(state);
    }
}

/// True only for enabled bundled first-party packages whose id is listed in
/// the host trust table. The manifest V5 `inline` flag is ignored for every
/// other plugin, including unbundled packages that reuse a trusted id.
pub fn is_trusted_inline_plugin(installed: &plugin_packages::InstalledPlugin) -> bool {
    installed.enabled
        && installed.bundled
        && installed.package.runtime != plugin_packages::PluginRuntime::Declarative
        && crate::bundled_plugins::bundled_policy_for(&installed.package.id).is_some()
}

/// K6′ condition 4: the bundled package must still declare the capabilities
/// its inline scope needs (query scan + opening a result). A package missing
/// them is skipped silently — no error row and no guidance row.
fn inline_scope_permissions_granted(installed: &plugin_packages::InstalledPlugin) -> bool {
    let permissions = &installed.package.permissions;
    let reads_local_data = !permissions.filesystem_read.is_empty();
    let spawns_programs = !permissions.process_spawn.is_empty();
    match installed.package.id.as_str() {
        "com.pipit.agent-sessions" => reads_local_data && spawns_programs,
        "com.pipit.ide-projects" => {
            reads_local_data
                && spawns_programs
                && permissions.allows_window_control("list")
                && permissions.allows_window_control("focus")
        }
        _ => true,
    }
}

/// True when a plugin query failed because the worker (or its init) timed out
/// — the only failures that gate an inline scope into cold-start warm-up.
fn is_inline_timeout_error(error: &str) -> bool {
    error == pipit_plugin_supervisor::PLUGIN_TIMEOUT_MESSAGE
        || error == pipit_plugin_supervisor::PLUGIN_TIMEOUT_OR_IO_MESSAGE
        || error == pipit_plugin_supervisor::PLUGIN_INIT_FAILURE_MESSAGE
}

/// Records that a scope finished a successful query (scan done / cache hit),
/// clearing a cold-start timeout warm-up gate for its inline scope (K6′).
pub fn mark_inline_scope_warmed(state: &mut KernelState, plugin_id: &str, raw_scope_id: &str) {
    state
        .inline_query
        .clear_warming_up(&format!("{plugin_id}:{raw_scope_id}"));
}

fn inline_query_targets(
    state: &KernelState,
    query: &str,
    scope_filter: Option<(&str, &str)>,
) -> Vec<DynamicQueryRequest> {
    let mut targets = Vec::new();
    for installed in &state.installed_plugins {
        if !is_trusted_inline_plugin(installed) || !inline_scope_permissions_granted(installed) {
            continue;
        }
        if scope_filter.is_some_and(|(plugin_id, _)| installed.package.id != plugin_id) {
            continue;
        }
        if !matches!(
            dynamic_scope_preflight(
                &installed.package,
                state.plugin_settings_cache.get(&installed.package.id),
            ),
            DynamicScopePreflight::Query
        ) {
            continue;
        }
        for scope in installed.package.scopes.iter().filter(|scope| scope.inline) {
            if scope_filter.is_some_and(|(_, raw_scope)| scope.id != raw_scope) {
                continue;
            }
            // Global "全部" search only queries sources the user configured as
            // default-search sources. Entering a tab still queries its scope
            // through the scoped dynamic lane; explicit colon/prefix tools
            // (web history) pass a scope_filter and keep working either way.
            if scope_filter.is_none()
                && !state
                    .settings
                    .default_search_enabled_for_plugin_scope(&installed.package.id, &scope.id)
            {
                continue;
            }
            // K6′ fallback: a scope whose cold first scan timed out stays out
            // of inline routing until it completes a scan / cache hit.
            if state
                .inline_query
                .is_warming_up(&format!("{}:{}", installed.package.id, scope.id))
            {
                continue;
            }
            if targets.len() >= MAX_INLINE_QUERY_SLOTS {
                return targets;
            }
            targets.push(DynamicQueryRequest::new(
                installed.package.id.clone(),
                format!("{}:{}", installed.package.id, scope.id),
                scope.id.clone(),
                query.to_owned(),
            ));
        }
    }
    targets
}

fn submit_inline_pending(state: &mut KernelState) {
    let query = state.inline_query.query.clone();
    if query.is_empty() {
        return;
    }
    struct InlineBatchGroup {
        plugin_id: String,
        pairs: Vec<(String, String)>,
        slot_indices: Vec<usize>,
    }
    let mut groups: Vec<InlineBatchGroup> = Vec::new();
    for (index, slot) in state.inline_query.slots.iter().enumerate() {
        if slot.complete || slot.request_id.is_some() {
            continue;
        }
        if slot.request.query != query {
            continue;
        }
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.plugin_id == slot.request.plugin_id)
        {
            group
                .pairs
                .push((slot.request.raw_scope_id.clone(), query.clone()));
            group.slot_indices.push(index);
        } else {
            groups.push(InlineBatchGroup {
                plugin_id: slot.request.plugin_id.clone(),
                pairs: vec![(slot.request.raw_scope_id.clone(), query.clone())],
                slot_indices: vec![index],
            });
        }
    }
    for group in groups {
        let Some(plugin) = state
            .installed_plugins
            .iter()
            .find(|installed| {
                installed.package.id == group.plugin_id && is_trusted_inline_plugin(installed)
            })
            .cloned()
        else {
            for index in group.slot_indices {
                if let Some(slot) = state.inline_query.slots.get_mut(index) {
                    slot.complete = true;
                }
            }
            continue;
        };
        let request_ids = state.plugin_service.query_batch(
            Arc::new(plugin),
            state.plugin_settings_cache.clone(),
            group.pairs,
            20,
        );
        for (index, request_id) in group.slot_indices.into_iter().zip(request_ids) {
            if let Some(slot) = state.inline_query.slots.get_mut(index) {
                slot.request_id = Some(request_id);
            }
        }
    }
}

/// Updates the inline global-query session for an unscoped `all` query. The
/// first evaluation of a query fills cached slots immediately and schedules
/// (Debounced) or submits (Immediate/Retry) the remaining slots as bounded
/// per-plugin batches; repeated evaluations for the same query keep the
/// existing slots and in-flight request ids.
pub fn update_inline_query(state: &mut KernelState, query: &str, mode: DynamicQueryMode) {
    update_inline_query_matching(state, query, mode, None);
}

/// Updates only one trusted inline scope (used by the colon web-tool mode so
/// it can query the browser-history scope without waking other plugins).
pub fn update_inline_query_for_scope(
    state: &mut KernelState,
    plugin_id: &str,
    raw_scope_id: &str,
    query: &str,
    mode: DynamicQueryMode,
) {
    update_inline_query_matching(state, query, mode, Some((plugin_id, raw_scope_id)));
}

fn update_inline_query_matching(
    state: &mut KernelState,
    query: &str,
    mode: DynamicQueryMode,
    scope_filter: Option<(&str, &str)>,
) {
    let query = query.trim();
    if query.is_empty() || query.chars().count() < MIN_INLINE_QUERY_CHARS {
        state.dynamic_query_debounce.cancel();
        cancel_inline_batch_requests(&state.inline_query, &state.plugin_service);
        state.inline_query.reset();
        return;
    }
    let targets = inline_query_targets(state, query, scope_filter);
    let same_slots = state.inline_query.query == query
        && state.inline_query.slots.len() == targets.len()
        && state
            .inline_query
            .slots
            .iter()
            .zip(targets.iter())
            .all(|(slot, request)| &slot.request == request);
    if same_slots {
        let has_unsubmitted = state
            .inline_query
            .slots
            .iter()
            .any(|slot| !slot.complete && slot.request_id.is_none());
        match mode {
            DynamicQueryMode::Immediate | DynamicQueryMode::Retry => {
                if has_unsubmitted {
                    state.dynamic_query_debounce.cancel();
                    submit_inline_pending(state);
                }
            }
            DynamicQueryMode::Debounced => {
                if has_unsubmitted {
                    let pending_matches =
                        state
                            .dynamic_query_debounce
                            .pending()
                            .is_some_and(|pending| {
                                state.inline_query.slots.iter().any(|slot| {
                                    !slot.complete
                                        && slot.request_id.is_none()
                                        && slot.request == pending.request
                                })
                            });
                    if !pending_matches {
                        state.dynamic_query_debounce.cancel();
                        if let Some(slot) = state
                            .inline_query
                            .slots
                            .iter()
                            .find(|slot| !slot.complete && slot.request_id.is_none())
                        {
                            state.dynamic_query_debounce.schedule(slot.request.clone());
                        }
                    }
                } else {
                    state.dynamic_query_debounce.cancel();
                }
            }
        }
        return;
    }

    state.dynamic_query_debounce.cancel();
    cancel_inline_batch_requests(&state.inline_query, &state.plugin_service);
    state.inline_query.reset();
    state.inline_query.query = query.to_owned();
    let now = Instant::now();
    let mut first_pending: Option<DynamicQueryRequest> = None;
    for request in targets {
        let cached = state.dynamic_query_cache.get(&request.cache_key(), now);
        let (items, complete) = match cached {
            Some(items) => (items, true),
            None => {
                if first_pending.is_none() {
                    first_pending = Some(request.clone());
                }
                (Vec::new(), false)
            }
        };
        state.inline_query.slots.push(InlineQuerySlot {
            request,
            generation: state.inline_query.generation,
            request_id: None,
            items,
            complete,
        });
    }
    match mode {
        DynamicQueryMode::Debounced => {
            if let Some(request) = first_pending {
                state.dynamic_query_debounce.schedule(request);
            }
        }
        DynamicQueryMode::Immediate | DynamicQueryMode::Retry => {
            submit_inline_pending(state);
        }
    }
}

pub struct InlinePluginQueryAcceptContext<'a> {
    pub request_id: u64,
    pub event_plugin_id: &'a str,
    pub event_raw_scope_id: &'a str,
    pub event_query: &'a str,
    pub event_items: Vec<DynamicPluginItem>,
    pub event_error: Option<String>,
}

/// Accepts one inline `PluginQueryFinished` event only when it still matches
/// a current trusted slot, request id, scope and query. Successful results are
/// cached under the plugin/raw-scope/query key; errors clear the slot without
/// caching so stale or failed responses never overwrite the current query.
pub fn accept_and_cache_inline_plugin_query(
    state: &mut KernelState,
    context: InlinePluginQueryAcceptContext<'_>,
    now: Instant,
) -> bool {
    let expected_scope_id = format!("{}:{}", context.event_plugin_id, context.event_raw_scope_id);
    let trusted_target = state.installed_plugins.iter().any(|installed| {
        is_trusted_inline_plugin(installed)
            && inline_scope_permissions_granted(installed)
            && installed.package.id == context.event_plugin_id
            && installed
                .package
                .scopes
                .iter()
                .any(|scope| scope.inline && scope.id == context.event_raw_scope_id)
    });
    if !trusted_target {
        return false;
    }
    enum InlineAcceptOutcome {
        Done,
        Timeout,
        Success(Vec<DynamicPluginItem>),
    }
    let current_generation = state.inline_query.generation;
    let outcome = {
        let Some(slot) = state.inline_query.slots.iter_mut().find(|slot| {
            slot.generation == current_generation
                && slot.request.plugin_id == context.event_plugin_id
                && slot.request.raw_scope_id == context.event_raw_scope_id
                && slot.request.resolved_scope_id == expected_scope_id
                && slot.request.query == context.event_query
                && slot.request_id == Some(context.request_id)
        }) else {
            return false;
        };
        slot.request_id = None;
        slot.complete = true;
        if let Some(error) = context.event_error {
            slot.items.clear();
            // K6′ fallback: only a cold-start timeout gates the scope until a
            // scan completes; every other error keeps the existing empty result.
            if is_inline_timeout_error(&error) {
                InlineAcceptOutcome::Timeout
            } else {
                InlineAcceptOutcome::Done
            }
        } else {
            slot.items = context.event_items;
            InlineAcceptOutcome::Success(slot.items.clone())
        }
    };
    match outcome {
        InlineAcceptOutcome::Timeout => {
            state.inline_query.mark_warming_up(expected_scope_id);
        }
        InlineAcceptOutcome::Done => {}
        InlineAcceptOutcome::Success(items) => {
            state.inline_query.clear_warming_up(&expected_scope_id);
            state.dynamic_query_cache.insert(
                DynamicQueryCacheKey::new(
                    context.event_plugin_id.to_owned(),
                    context.event_raw_scope_id.to_owned(),
                    context.event_query.to_owned(),
                ),
                items,
                now,
            );
        }
    }
    true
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
