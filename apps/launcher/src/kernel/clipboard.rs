//! Clipboard history domain helpers: bounded entry insertion and preview
//! formatting. Persistent storage and OS clipboard watching stay in the shell.

use crate::commands::ClipboardEntry;

use super::pages::truncate_chars;

pub(crate) fn push_clipboard_entry(entries: &mut Vec<ClipboardEntry>, entry: ClipboardEntry) {
    const MAX_ENTRIES: usize = 100;
    const MAX_BYTES: usize = 512 * 1024;

    entries.retain(|existing| existing.text != entry.text);
    entries.insert(0, entry);
    entries.truncate(MAX_ENTRIES);
    let mut total_bytes = 0usize;
    let mut keep = entries.len();
    for (index, item) in entries.iter().enumerate() {
        total_bytes = total_bytes.saturating_add(item.text.len());
        if total_bytes > MAX_BYTES {
            keep = index.max(1);
            break;
        }
    }
    entries.truncate(keep);
}

pub(crate) fn clipboard_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "（空白文本）".to_owned()
    } else {
        truncate_chars(&collapsed, 110)
    }
}

pub(crate) fn clipboard_text_stats(text: &str) -> (usize, usize) {
    (text.chars().count(), text.lines().count().max(1))
}

#[cfg(test)]
#[path = "tests/clipboard.rs"]
mod tests;
