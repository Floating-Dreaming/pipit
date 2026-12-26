//! Unit tests for `kernel::clipboard`.

use super::*;
use crate::commands::ClipboardEntry;

#[test]
fn clipboard_entries_deduplicate_and_move_the_latest_text_to_front() {
    let mut entries = Vec::new();
    push_clipboard_entry(
        &mut entries,
        ClipboardEntry {
            sequence: 1,
            text: "first".into(),
        },
    );
    push_clipboard_entry(
        &mut entries,
        ClipboardEntry {
            sequence: 2,
            text: "second".into(),
        },
    );
    push_clipboard_entry(
        &mut entries,
        ClipboardEntry {
            sequence: 3,
            text: "first".into(),
        },
    );

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].text, "first");
    assert_eq!(entries[0].sequence, 3);
    assert_eq!(entries[1].text, "second");
}

#[test]
fn clipboard_entries_stay_bounded_by_count_and_bytes() {
    let mut entries = Vec::new();
    for index in 0..150 {
        push_clipboard_entry(
            &mut entries,
            ClipboardEntry {
                sequence: index,
                text: format!("value-{index:04}"),
            },
        );
    }
    assert_eq!(entries.len(), 100);
    assert_eq!(entries[0].sequence, 149);

    let mut entries = Vec::new();
    for index in 0..20 {
        push_clipboard_entry(
            &mut entries,
            ClipboardEntry {
                sequence: index,
                text: format!("{index:02}{}", "x".repeat(64 * 1024 - 2)),
            },
        );
    }
    assert_eq!(entries.len(), 8);
    assert!(entries.iter().map(|entry| entry.text.len()).sum::<usize>() <= 512 * 1024);
}
