//! Clipboard history domain helpers: bounded entry insertion, dedupe,
//! display formatting, and previews. Persistent storage and OS clipboard
//! watching stay in the shell.

use std::path::PathBuf;

use pipit_protocol::view::{ClipboardImageInfo, ClipboardPayload};

use crate::commands::ClipboardEntry;

use super::pages::truncate_chars;

/// Image entries kept in memory. Mirrors
/// `pipit_platform_api::clipboard_image::MAX_IMAGE_ENTRIES`; the kernel cannot
/// depend on platform crates, so the numbers are pinned by test.
pub const MAX_IMAGE_ENTRIES: usize = 8;
/// Total bytes of image entries kept in memory. Mirrors
/// `pipit_platform_api::clipboard_image::MAX_IMAGE_TOTAL_BYTES`.
pub const MAX_IMAGE_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// Characters kept in the page preview block.
pub const PREVIEW_MAX_CHARS: usize = 2000;
/// Plain text at or below this size/line count is shown directly in the list
/// row instead of opening the preview dialog.
pub const SHORT_TEXT_MAX_CHARS: usize = 100;
pub const SHORT_TEXT_MAX_LINES: usize = 2;

const MAX_TEXT_ENTRIES: usize = 100;
const MAX_TEXT_BYTES: usize = 512 * 1024;
const TITLE_MAX_CHARS: usize = 72;

/// Builds a text history entry.
pub fn text_entry(sequence: u64, text: String) -> ClipboardEntry {
    ClipboardEntry {
        sequence,
        payload: ClipboardPayload::Text { text },
    }
}

/// Builds an image history entry.
pub fn image_entry(sequence: u64, image: ClipboardImageInfo) -> ClipboardEntry {
    ClipboardEntry {
        sequence,
        payload: ClipboardPayload::Image(image),
    }
}

/// Inserts an entry at the front, dedupes, and enforces the bounds. Returns
/// the staged image files that were replaced or evicted so the shell can
/// delete them. Text (100 entries / 512 KiB) and images (8 entries / 32 MiB)
/// are bounded separately and never evict each other.
pub fn push_clipboard_entry(
    entries: &mut Vec<ClipboardEntry>,
    entry: ClipboardEntry,
) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    match &entry.payload {
        ClipboardPayload::Text { text } => {
            entries.retain(|existing| match &existing.payload {
                ClipboardPayload::Text {
                    text: existing_text,
                } => existing_text != text,
                ClipboardPayload::Image(_) => true,
            });
        }
        ClipboardPayload::Image(image) => {
            entries.retain(|existing| match &existing.payload {
                ClipboardPayload::Image(existing_image)
                    if existing_image.fingerprint == image.fingerprint
                        && existing_image.width == image.width
                        && existing_image.height == image.height =>
                {
                    removed.push(existing_image.file.clone());
                    false
                }
                _ => true,
            });
        }
    }
    entries.insert(0, entry);

    let mut image_count = 0usize;
    let mut image_bytes = 0u64;
    entries.retain(|existing| {
        let ClipboardPayload::Image(image) = &existing.payload else {
            return true;
        };
        image_count += 1;
        image_bytes = image_bytes.saturating_add(image.bytes);
        let keep = image_count <= MAX_IMAGE_ENTRIES
            && !(image_bytes > MAX_IMAGE_TOTAL_BYTES && image_count > 1);
        if !keep {
            removed.push(image.file.clone());
        }
        keep
    });

    let mut text_count = 0usize;
    let mut total_bytes = 0usize;
    entries.retain(|existing| {
        let ClipboardPayload::Text { text } = &existing.payload else {
            return true;
        };
        text_count += 1;
        if text_count > MAX_TEXT_ENTRIES {
            return false;
        }
        total_bytes = total_bytes.saturating_add(text.len());
        !(total_bytes > MAX_TEXT_BYTES && text_count > 1)
    });
    removed
}

/// True when the filter should let image entries through: no filter, or a
/// filter that names images (`图片` / `img` / `图`).
pub fn filter_allows_images(filter: &str) -> bool {
    let trimmed = filter.trim().to_lowercase();
    trimmed.is_empty() || matches!(trimmed.as_str(), "图片" | "img" | "图")
}

/// True when the entry satisfies every pre-lowercased search term. Text
/// entries match their lowercase content; image entries match only when the
/// filter allows images.
pub fn clipboard_entry_matches(
    entry: &ClipboardEntry,
    terms: &[String],
    include_images: bool,
) -> bool {
    if terms.is_empty() {
        return match &entry.payload {
            ClipboardPayload::Text { .. } => true,
            ClipboardPayload::Image(_) => include_images,
        };
    }
    match &entry.payload {
        ClipboardPayload::Text { text } => {
            let lower = text.to_lowercase();
            terms.iter().all(|term| lower.contains(term))
        }
        ClipboardPayload::Image(_) => include_images,
    }
}

/// Splits and lowercases a filter for [clipboard_entry_matches].
pub fn filter_terms(filter: &str) -> Vec<String> {
    filter
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
}

/// Collapses the first line into the list title: whitespace collapsed, cut at
/// 72 characters, and marked with ⏎ when the text has more than one line.
pub fn clipboard_title(text: &str) -> String {
    let first_line = text.lines().next().unwrap_or("");
    let collapsed = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = if collapsed.is_empty() {
        if text.trim().is_empty() {
            "（空白文本）".to_owned()
        } else {
            truncate_chars(
                &text.split_whitespace().collect::<Vec<_>>().join(" "),
                TITLE_MAX_CHARS,
            )
        }
    } else {
        truncate_chars(&collapsed, TITLE_MAX_CHARS)
    };
    if text.lines().count() > 1 {
        title.push_str(" ⏎");
    }
    title
}

/// True when a text entry is too long to show inline and should open the
/// preview dialog on click.
pub fn clipboard_needs_preview(text: &str) -> bool {
    let (chars, lines) = clipboard_text_stats(text);
    chars > SHORT_TEXT_MAX_CHARS || lines > SHORT_TEXT_MAX_LINES
}

/// Full single-line title for short text entries: all lines are kept and
/// separated with a visible return mark so nothing is hidden in the row.
pub fn clipboard_inline_title(text: &str) -> String {
    let joined = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(" ⏎ ");
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "（空白文本）".to_owned()
    } else {
        joined
    }
}

/// Single-line preview for the clipboard page rows.
pub fn clipboard_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "（空白文本）".to_owned()
    } else {
        truncate_chars(&collapsed, 110)
    }
}

/// Full-text preview keeping line breaks, bounded to [PREVIEW_MAX_CHARS].
pub fn clipboard_full_preview(text: &str) -> String {
    let preview = truncate_chars(text, PREVIEW_MAX_CHARS);
    if preview.trim().is_empty() {
        "（空白文本）".to_owned()
    } else {
        preview
    }
}

pub fn clipboard_text_stats(text: &str) -> (usize, usize) {
    (text.chars().count(), text.lines().count().max(1))
}

/// Human readable size: B, KB, or MB with one decimal.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} B")
    } else if value < MB {
        format!("{:.1} KB", value / KB)
    } else {
        format!("{:.1} MB", value / MB)
    }
}

#[cfg(test)]
#[path = "tests/clipboard.rs"]
mod tests;
