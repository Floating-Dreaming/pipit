//! Declarative page and plugin query/action completion events.
use super::prelude::*;
pub(crate) fn on_page_action(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: String,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_action(&view, state, &key);
    }
}

pub(crate) fn on_page_filter_edited(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    text: String,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_filter_edited(&view, state, &text);
    }
}

pub(crate) fn on_page_row_selected(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_row_selected(&view, state, index);
    }
}

pub(crate) fn on_page_row_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_row_activated(&view, state, index);
    }
}

pub(crate) fn on_page_row_secondary_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_row_secondary_activated(&view, state, index);
    }
}

pub(crate) fn on_page_move_selection(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    delta: i32,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_move_selection(&view, state, delta);
    }
}

pub(crate) fn on_page_detail_scroll(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    direction: i32,
    page: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_detail_scroll(&view, state, direction, page);
    }
}

pub(crate) fn on_page_block_copy(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_page_block_copy(&view, state, index);
    }
}

pub(crate) fn on_page_closed(state: &Rc<RefCell<AppState>>) {
    let mut state_ref = state.borrow_mut();
    let mut selected_key = state_ref.selected_key;
    restore_selection_after_page_close(&state_ref.active_page, &mut selected_key);
    state_ref.selected_key = selected_key;
    state_ref.active_page = None;
}

/// Payload for a completed dynamic plugin query event.
pub(crate) struct PluginQueryFinishedEvent {
    pub(crate) request_id: u64,
    pub(crate) plugin_id: String,
    pub(crate) scope_id: String,
    pub(crate) query: String,
    pub(crate) items: Vec<DynamicPluginItem>,
    pub(crate) error: Option<String>,
}

pub(crate) fn on_plugin_query_finished(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    event: PluginQueryFinishedEvent,
) {
    let PluginQueryFinishedEvent {
        request_id,
        plugin_id,
        scope_id,
        query,
        items,
        error,
    } = event;
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let inline_has_rows = !items.is_empty();
    let (accepted, scoped_accepted) = {
        let mut state_ref = state.borrow_mut();
        let scoped_accepted = {
            let KernelState {
                plugin_query_generation,
                dynamic_plugin_owner,
                dynamic_plugin_scope_id,
                dynamic_plugin_query,
                dynamic_plugin_items,
                dynamic_plugin_error,
                dynamic_query_cache,
                ..
            } = &mut state_ref.core;
            let owner_matches = dynamic_plugin_owner
                .as_ref()
                .is_some_and(|plugin| plugin.package.id == plugin_id);
            accept_and_cache_plugin_query(
                dynamic_query_cache,
                dynamic_plugin_query,
                dynamic_plugin_items,
                dynamic_plugin_error,
                PluginQueryAcceptContext {
                    current_generation: *plugin_query_generation,
                    request_id,
                    owner_matches,
                    current_resolved_scope_id: dynamic_plugin_scope_id.as_str(),
                    event_plugin_id: &plugin_id,
                    event_raw_scope_id: &scope_id,
                    event_query: &query,
                    event_items: items.clone(),
                    event_error: error.clone(),
                },
                Instant::now(),
            )
        };
        if scoped_accepted {
            (true, true)
        } else {
            let inline_accepted = accept_and_cache_inline_plugin_query(
                &mut state_ref.core,
                InlinePluginQueryAcceptContext {
                    request_id,
                    event_plugin_id: &plugin_id,
                    event_raw_scope_id: &scope_id,
                    event_query: &query,
                    event_items: items,
                    event_error: error.clone(),
                },
                Instant::now(),
            );
            (inline_accepted, false)
        }
    };
    if scoped_accepted && error.is_none() {
        // K6′ fallback: a successful scoped query means this scope finished a
        // scan (or had a cache hit), so its inline scope may rejoin the lane.
        let mut state_ref = state.borrow_mut();
        mark_inline_scope_warmed(&mut state_ref.core, &plugin_id, &scope_id);
    }
    if accepted {
        if scoped_accepted {
            refresh_current_view(&view, state);
        } else if inline_has_rows {
            // Inline completions only add rows to the local results already
            // computed for this keystroke; reusing the cached base avoids
            // re-running the full catalog search for every responding scope.
            // Empty inline answers leave the model unchanged, so skip the
            // rebuild/relayout entirely (most scopes answer empty).
            refresh_current_view_cached(&view, state, true);
        }
        if scoped_accepted && let Some(error) = error {
            view.set_status(&format!("插件查询失败：{error}"));
        }
    }
}

pub(crate) fn on_plugin_action_finished(
    weak_view: &LauncherHandle,
    outcome: Option<DynamicActionOutcome>,
    error: Option<String>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if let Some(error) = error {
        view.set_status(&format!("插件执行失败：{error}"));
    } else if let Some(outcome) = outcome {
        apply_plugin_action_outcome(&view, outcome);
    }
}
