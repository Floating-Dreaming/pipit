//! Unit tests for `kernel::clipboard`.

use std::path::PathBuf;

use pipit_protocol::view::{ClipboardImageInfo, ClipboardPayload, IconImage};

use super::*;
use crate::commands::ClipboardEntry;

fn image(sequence: u64, width: u32, height: u32, pixel: u8) -> ClipboardEntry {
    let thumbnail = IconImage {
        width: 2,
        height: 2,
        rgba: vec![pixel; 16].into(),
    };
    image_entry(
        sequence,
        ClipboardImageInfo {
            file: PathBuf::from(format!("clipboard-images/{sequence}.png")),
            width,
            height,
            bytes: 1024,
            fingerprint: u64::from(pixel),
            thumbnail: Some(thumbnail),
        },
    )
}

fn files(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

fn text_of(entry: &ClipboardEntry) -> &str {
    entry.text().expect("text entry")
}

#[test]
fn clipboard_entries_deduplicate_and_move_the_latest_text_to_front() {
    let mut entries = Vec::new();
    assert!(push_clipboard_entry(&mut entries, text_entry(1, "first".into())).is_empty());
    assert!(push_clipboard_entry(&mut entries, text_entry(2, "second".into())).is_empty());
    assert!(push_clipboard_entry(&mut entries, text_entry(3, "first".into())).is_empty());

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].sequence, 3);
    assert_eq!(text_of(&entries[0]), "first");
    assert_eq!(entries[1].sequence, 2);
}

#[test]
fn clipboard_text_entries_stay_bounded_by_count_and_bytes() {
    let mut entries = Vec::new();
    for index in 0..150 {
        push_clipboard_entry(&mut entries, text_entry(index, format!("value-{index:04}")));
    }
    assert_eq!(entries.len(), 100);
    assert_eq!(entries[0].sequence, 149);

    let mut entries = Vec::new();
    for index in 0..20 {
        push_clipboard_entry(
            &mut entries,
            text_entry(index, format!("{index:02}{}", "x".repeat(64 * 1024 - 2))),
        );
    }
    assert_eq!(entries.len(), 8);
    let total: usize = entries
        .iter()
        .map(|entry| entry.text().map_or(0, str::len))
        .sum();
    assert!(total <= 512 * 1024);
}

#[test]
fn image_entries_stay_bounded_at_eight_and_evictions_return_file_paths() {
    let mut entries = Vec::new();
    for sequence in 1..=10u64 {
        let removed =
            push_clipboard_entry(&mut entries, image(sequence, 3840, 2160, sequence as u8));
        if sequence <= MAX_IMAGE_ENTRIES as u64 {
            assert!(removed.is_empty());
        }
    }
    assert_eq!(entries.len(), MAX_IMAGE_ENTRIES);
    let image_sequences: Vec<u64> = entries
        .iter()
        .filter(|entry| matches!(entry.payload, ClipboardPayload::Image(_)))
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(image_sequences, vec![10, 9, 8, 7, 6, 5, 4, 3]);
    let last_removed = push_clipboard_entry(&mut entries, image(11, 3840, 2160, 11));
    assert_eq!(
        files(&last_removed),
        vec!["clipboard-images/3.png".to_owned()]
    );
}

#[test]
fn image_entries_stay_bounded_by_total_bytes() {
    let mut entries = Vec::new();
    for sequence in 1..=5u64 {
        let mut entry = image(sequence, 100, 100, sequence as u8);
        if let ClipboardPayload::Image(info) = &mut entry.payload {
            info.bytes = 8 * 1024 * 1024;
        }
        let removed = push_clipboard_entry(&mut entries, entry);
        if sequence <= 4 {
            assert!(removed.is_empty(), "4 x 8 MiB fits the 32 MiB budget");
        } else {
            assert_eq!(
                files(&removed),
                vec!["clipboard-images/1.png".to_owned()],
                "the 5th 8 MiB image evicts the oldest"
            );
        }
    }
    assert_eq!(entries.len(), 4);
}

#[test]
fn identical_image_fingerprint_replaces_the_old_entry_and_returns_its_file() {
    let mut entries = Vec::new();
    push_clipboard_entry(&mut entries, image(1, 800, 600, 7));
    push_clipboard_entry(&mut entries, text_entry(2, "between".into()));
    let removed = push_clipboard_entry(&mut entries, image(3, 800, 600, 7));
    assert_eq!(files(&removed), vec!["clipboard-images/1.png".to_owned()]);
    let image_sequences: Vec<u64> = entries
        .iter()
        .filter(|entry| matches!(entry.payload, ClipboardPayload::Image(_)))
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(image_sequences, vec![3]);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].sequence, 3);

    // A different fingerprint is a different image.
    let removed = push_clipboard_entry(&mut entries, image(4, 800, 600, 9));
    assert!(removed.is_empty());
    assert_eq!(
        entries
            .iter()
            .filter(|entry| matches!(entry.payload, ClipboardPayload::Image(_)))
            .count(),
        2
    );
}

#[test]
fn text_and_image_entries_do_not_count_against_each_other() {
    let mut entries = Vec::new();
    for sequence in 1..=8u64 {
        push_clipboard_entry(&mut entries, image(sequence, 100, 100, sequence as u8));
    }
    for index in 1..=5 {
        push_clipboard_entry(
            &mut entries,
            text_entry(100 + index, format!("text {index}")),
        );
    }
    assert_eq!(
        entries
            .iter()
            .filter(|entry| matches!(entry.payload, ClipboardPayload::Image(_)))
            .count(),
        8
    );
    assert_eq!(
        entries
            .iter()
            .filter(|entry| matches!(entry.payload, ClipboardPayload::Text { .. }))
            .count(),
        5
    );
}

#[test]
fn filter_terms_match_text_case_insensitively_and_images_only_for_image_terms() {
    let entries = vec![
        text_entry(1, "Hello PIPIT World".into()),
        image(2, 1024, 768, 5),
    ];
    let text = &entries[0];
    assert!(clipboard_entry_matches(text, &filter_terms("hello"), false));
    assert!(clipboard_entry_matches(
        text,
        &filter_terms("pipit world"),
        false
    ));
    assert!(!clipboard_entry_matches(
        text,
        &filter_terms("nothing"),
        true
    ));

    let clip = &entries[1];
    assert!(!filter_allows_images("hello"));
    assert!(filter_allows_images(""));
    assert!(filter_allows_images("图片"));
    assert!(filter_allows_images("IMG"));
    assert!(filter_allows_images("图"));
    assert!(clipboard_entry_matches(clip, &filter_terms(""), true));
    assert!(clipboard_entry_matches(clip, &filter_terms("图片"), true));
    assert!(!clipboard_entry_matches(clip, &filter_terms("图片"), false));
}

#[test]
fn format_bytes_picks_unit_and_precision() {
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(1024), "1.0 KB");
    assert_eq!(format_bytes(1536), "1.5 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(format_bytes(8 * 1024 * 1024), "8.0 MB");
}

#[test]
fn clipboard_title_collapses_first_line_and_marks_multiline() {
    assert_eq!(clipboard_title("hello   world"), "hello world");
    assert_eq!(clipboard_title("first line\nsecond line"), "first line ⏎");
    assert_eq!(clipboard_title("single"), "single");
    assert_eq!(clipboard_title("   "), "（空白文本）");

    let long = "字".repeat(100);
    let title = clipboard_title(&long);
    assert!(title.chars().count() <= 73, "title was {title}");
    assert!(title.ends_with('…'));
}

#[test]
fn full_preview_keeps_line_breaks_and_is_bounded() {
    let text = "line one\nline two\n".to_owned() + &"x".repeat(1000);
    let preview = clipboard_full_preview(&text);
    assert!(preview.starts_with("line one\nline two"));
    assert!(preview.chars().count() <= PREVIEW_MAX_CHARS + 1);
    assert_eq!(clipboard_full_preview("  "), "（空白文本）");
    assert_eq!(clipboard_full_preview("a\nb"), "a\nb");
}

#[test]
fn empty_history_helpers_are_safe() {
    let entries: Vec<ClipboardEntry> = Vec::new();
    assert!(entries.is_empty());
    assert_eq!(clipboard_title(""), "（空白文本）");
    assert_eq!(clipboard_text_stats("a\nb"), (3, 2));
    assert_eq!(MAX_IMAGE_TOTAL_BYTES, 32 * 1024 * 1024);
}
