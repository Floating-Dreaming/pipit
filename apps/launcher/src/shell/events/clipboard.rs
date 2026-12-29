//! Clipboard capture and clipboard settings events.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use pipit_protocol::view::{ClipboardImageInfo, ClipboardPayload};

use super::prelude::*;

/// Window in which the next captured image with the same dimensions as the
/// one the launcher just wrote back is treated as a self-triggered echo.
const IMAGE_SELF_WRITE_WINDOW: Duration = Duration::from_millis(1_500);

#[derive(Clone, Copy)]
struct SuppressedImageCapture {
    width: u32,
    height: u32,
    deadline: Instant,
}

static SUPPRESSED_IMAGE_CAPTURE: Mutex<Option<SuppressedImageCapture>> = Mutex::new(None);

/// Marks the next captured image with this size (within 1.5 s) as the echo of
/// a paste-back the launcher itself wrote to the OS clipboard.
pub(crate) fn suppress_next_image_capture(width: u32, height: u32) {
    if let Ok(mut slot) = SUPPRESSED_IMAGE_CAPTURE.lock() {
        *slot = Some(SuppressedImageCapture {
            width,
            height,
            deadline: Instant::now() + IMAGE_SELF_WRITE_WINDOW,
        });
    }
}

/// Drops a pending suppression window when the paste-back write failed, so a
/// same-size user capture inside the window is not swallowed.
pub(crate) fn clear_suppressed_image_capture() {
    if let Ok(mut slot) = SUPPRESSED_IMAGE_CAPTURE.lock() {
        *slot = None;
    }
}

/// Consumes the pending suppression window on the next image capture. Only a
/// matching size inside the window is suppressed; any other capture records
/// normally.
fn take_suppressed_image_capture(width: u32, height: u32) -> bool {
    let Ok(mut slot) = SUPPRESSED_IMAGE_CAPTURE.lock() else {
        return false;
    };
    match slot.take() {
        Some(suppressed) => {
            suppressed.width == width
                && suppressed.height == height
                && Instant::now() <= suppressed.deadline
        }
        None => false,
    }
}

/// Applies a captured clipboard text to kernel state (history, catalog,
/// current results) and returns the rows plus selected key for the view.
/// Clears stale navigation maps (`source_hints` and `more_scopes`) together
/// with the previous query's results so old rows cannot stay routable.
pub(crate) fn apply_clipboard_capture(
    state: &mut KernelState,
    text: String,
) -> (Vec<pipit_protocol::LauncherItem>, Option<u64>) {
    apply_clipboard_payload(state, ClipboardPayload::Text { text })
}

fn apply_clipboard_payload(
    state: &mut KernelState,
    payload: ClipboardPayload,
) -> (Vec<pipit_protocol::LauncherItem>, Option<u64>) {
    state.clipboard_sequence = state.clipboard_sequence.saturating_add(1);
    let sequence = state.clipboard_sequence;
    let entry = ClipboardEntry { sequence, payload };
    for file in push_clipboard_entry(&mut state.clipboard_entries, entry) {
        pipit_platform_windows::clipboard_image::remove_staged_file(&file);
    }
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

/// Text-only snapshot for the optional encrypted clipboard store. Image
/// entries are session-only and never persisted.
pub(crate) fn stored_text_entries(
    entries: &[ClipboardEntry],
) -> Vec<pipit_platform_windows::StoredClipboardEntry> {
    let captured_at = pipit_platform_windows::clipboard_store::now_unix();
    entries
        .iter()
        .filter_map(|entry| match &entry.payload {
            ClipboardPayload::Text { text } => Some(pipit_platform_windows::StoredClipboardEntry {
                text: text.clone(),
                captured_at,
            }),
            ClipboardPayload::Image(_) => None,
        })
        .collect()
}

fn refresh_after_capture(
    view: &pipit_ui::LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    rows: Vec<pipit_protocol::LauncherItem>,
    selected: Option<u64>,
    hint: &str,
) {
    view.set_rows(rows, selected);
    view.set_status(hint);
    view.request_redraw();
    if matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    ) {
        refresh_page_dynamic(view, state);
    }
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
        let (rows, selected) = apply_clipboard_capture(&mut state_ref.core, text);
        if state_ref.clipboard_persist {
            let stored = stored_text_entries(&state_ref.clipboard_entries);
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
    refresh_after_capture(&view, state, rows, selected, &hint);
}

pub(crate) fn on_clipboard_image_captured(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    image: ClipboardImageInfo,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if take_suppressed_image_capture(image.width, image.height) {
        pipit_platform_windows::clipboard_image::remove_staged_file(&image.file);
        return;
    }
    let (rows, selected, hint) = {
        let mut state_ref = state.borrow_mut();
        if state_ref.clipboard_watcher.is_none() {
            pipit_platform_windows::clipboard_image::remove_staged_file(&image.file);
            return;
        }
        let (rows, selected) =
            apply_clipboard_payload(&mut state_ref.core, ClipboardPayload::Image(image));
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
    refresh_after_capture(&view, state, rows, selected, &hint);
}

pub(crate) fn on_clipboard_image_skipped(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    reason: pipit_protocol::view::ClipboardSkipReason,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let message = reason.message();
    {
        let mut state_ref = state.borrow_mut();
        if state_ref.clipboard_watcher.is_none() {
            return;
        }
        state_ref.status_hint = message.to_owned();
        if let Some(ActivePage::Clipboard { status, .. }) = &mut state_ref.active_page {
            *status = message.to_owned();
        }
    }
    view.set_status(message);
    view.request_redraw();
    if matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    ) {
        refresh_page_dynamic(&view, state);
    }
}

pub(crate) fn on_clipboard_image_copied(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    error: Option<String>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if let Some(error) = error {
        let message = format!("无法复制到剪贴板：{error}");
        if matches!(
            state.borrow().active_page,
            Some(ActivePage::Clipboard { .. })
        ) {
            set_page_status(&view, state, &message);
        } else {
            view.set_status(&message);
            view.request_redraw();
        }
        return;
    }
    let close_page = matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    );
    if close_page {
        state.borrow_mut().active_page = None;
    }
    if view.is_page_open() {
        view.close_page();
    }
    let _ = view.hide();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_a_pending_suppression_window_lets_the_next_capture_through() {
        suppress_next_image_capture(640, 480);
        clear_suppressed_image_capture();
        assert!(!take_suppressed_image_capture(640, 480));

        suppress_next_image_capture(640, 480);
        assert!(take_suppressed_image_capture(640, 480));
        assert!(!take_suppressed_image_capture(640, 480));
    }
}
