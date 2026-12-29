//! Unit tests for `kernel::history`.

use super::*;
use crate::kernel::test_support::{result, test_kernel_state};

fn selected_with_group(mut result: SearchResult, id: u64, group: &str) -> SearchResult {
    result.item.id = id;
    result.item.group = group.into();
    result
}

#[test]
fn records_selected_result_title_instead_of_raw_query() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "he".into();
    let mut selected = result(Action::CopyText("health".into()), "health");
    selected.item.id = 7;
    state.current_results = vec![selected];

    record_successful_action(&mut state, 7);

    assert_eq!(
        state.search_history.most_used(10),
        vec!["health".to_owned()],
        "history should record the selected result title, not the typed query"
    );
    let entries = state.search_history.most_used_entries(10);
    assert!(entries[0].meta.is_some(), "meta should still be recorded");
}

#[test]
fn history_falls_back_to_query_when_selected_title_empty_or_missing() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "he".into();
    let mut selected = result(Action::CopyText("x".into()), "   ");
    selected.item.id = 9;
    state.current_results = vec![selected];

    record_successful_action(&mut state, 9);
    record_successful_action(&mut state, 404);

    assert_eq!(
        state.search_history.most_used(10),
        vec!["he".to_owned()],
        "blank title or missing result should fall back to the query"
    );
}

#[test]
fn clipboard_text_selection_is_never_recorded_in_history() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "hello-secret-line-123".into();
    let clipboard_text = "hello-secret-line-123";
    let selected = selected_with_group(
        result(Action::CopyClipboardEntry(42), clipboard_text),
        21,
        "剪贴板",
    );
    state.current_results = vec![selected];

    record_successful_action(&mut state, 21);

    assert!(
        state.search_history.most_used_entries(10).is_empty(),
        "selecting a clipboard result must not record its content in search history"
    );
    for record in state.search_history.most_used_entries(10) {
        assert!(!record.query.contains("hello-secret-line-123"));
        assert!(
            record
                .meta
                .as_ref()
                .is_none_or(|meta| meta.group_label != "剪贴板"),
            "clipboard metadata must not leak into search history"
        );
    }
}

#[test]
fn clipboard_image_selection_is_never_recorded_in_history() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "截图".into();
    let selected = selected_with_group(
        result(Action::CopyClipboardEntry(7), "图片 800×600"),
        22,
        "剪贴板",
    );
    state.current_results = vec![selected];

    record_successful_action(&mut state, 22);

    assert!(
        state.search_history.most_used_entries(10).is_empty(),
        "image clipboard titles must not be recorded in search history"
    );
}

#[test]
fn clipboard_action_without_clipboard_group_is_still_skipped() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "hello".into();
    let selected = selected_with_group(
        result(Action::CopyClipboardEntry(1), "hello world"),
        23,
        "建议",
    );
    state.current_results = vec![selected];

    record_successful_action(&mut state, 23);

    assert!(
        state.search_history.most_used_entries(10).is_empty(),
        "clipboard actions must be skipped even outside the clipboard group"
    );
}

#[test]
fn ordinary_selection_still_records_title_alongside_clipboard_skip() {
    let mut state = test_kernel_state();
    state.settings.search_history_enabled = true;
    state.query = "he".into();
    let clipboard = selected_with_group(
        result(Action::CopyClipboardEntry(9), "health secret"),
        31,
        "剪贴板",
    );
    let mut normal = result(Action::CopyText("health".into()), "health");
    normal.item.id = 32;
    normal.item.group = "应用".into();
    state.current_results = vec![clipboard, normal];

    record_successful_action(&mut state, 31);
    assert!(state.search_history.most_used_entries(10).is_empty());

    record_successful_action(&mut state, 32);
    assert_eq!(
        state.search_history.most_used(10),
        vec!["health".to_owned()],
        "ordinary results still record their title"
    );
}
