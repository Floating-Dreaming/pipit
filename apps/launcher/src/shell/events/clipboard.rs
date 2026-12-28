//! Clipboard capture and clipboard settings events.
use super::prelude::*;

/// Applies a captured clipboard text to kernel state (history, catalog,
/// current results) and returns the rows plus selected key for the view.
/// Clears stale navigation maps (`source_hints` and `more_scopes`) together
/// with the previous query's results so old rows cannot stay routable.
pub(crate) fn apply_clipboard_capture(
    state: &mut KernelState,
    text: String,
) -> (Vec<pipit_protocol::LauncherItem>, Option<u64>) {
    state.clipboard_sequence = state.clipboard_sequence.saturating_add(1);
    let sequence = state.clipboard_sequence;
    push_clipboard_entry(
        &mut state.clipboard_entries,
        ClipboardEntry { sequence, text },
    );
    let entries = state.clipboard_entries.clone();
    if let SearchBackend::Commands(catalog) = &mut state.backend {
        catalog.set_clipboard_entries(entries);
    }
    let query = state.query.clone();
    let (rows, results) = search_backend(
        &state.backend,
        &state.frecency,
        &state.search_history,
        &state.settings,
        &query,
    );
    let selected = demo_data::selected_key(&rows, state.selected_key);
    state.selected_key = selected;
    state.current_results = results;
    state.source_hints.clear();
    state.more_scopes.clear();
    (rows, selected)
}

pub(crate) fn on_clipboard_captured(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    text: String,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if text.is_empty() {
        return;
    }
    let (rows, selected, hint) = {
        let mut state_ref = state.borrow_mut();
        if state_ref.clipboard_watcher.is_none() {
            return;
        }
        let (rows, selected) = apply_clipboard_capture(&mut state_ref, text);
        if state_ref.clipboard_persist {
            let stored = state_ref
                .clipboard_entries
                .iter()
                .map(|entry| pipit_platform_windows::StoredClipboardEntry {
                    text: entry.text.clone(),
                    captured_at: pipit_platform_windows::clipboard_store::now_unix(),
                })
                .collect::<Vec<_>>();
            if let Err(e) = pipit_platform_windows::persist_clipboard_store(&stored) {
                state_ref.status_hint = format!("历史仅保留在内存中，保存失败：{e}");
            }
        }
        invalidate_action_panel(Some(&view), &mut state_ref);
        if let Some(ActivePage::Clipboard {
            status: page_status,
            ..
        }) = &mut state_ref.active_page
        {
            page_status.clear();
        }
        let hint = status_for_state(&state_ref);
        (rows, selected, hint)
    };

    view.set_rows(rows, selected);
    view.set_status(&hint);
    view.request_redraw();
    if matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    ) {
        refresh_page_dynamic(&view, state);
    }
}

pub(crate) fn on_settings_toggle_clipboard_persist(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        toggle_clipboard_persist_setting(&view, state, enabled);
    }
}

pub(crate) fn on_settings_toggle_clipboard_page(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        let close_page = {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.plugins.clipboard_page = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已启用剪贴板二级页面"
                } else {
                    "已关闭剪贴板二级页面"
                },
            );
            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                catalog.set_clipboard_page_enabled(enabled);
            }
            let should_close =
                !enabled && matches!(state_ref.active_page, Some(ActivePage::Clipboard { .. }));
            if should_close {
                state_ref.active_page = None;
            }
            should_close
        };
        if close_page {
            view.close_page();
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_clear_clipboard(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade() {
        clear_clipboard(&view, state);
        view.set_settings_feedback("已清空剪贴板历史", false);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}
