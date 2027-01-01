//! Declarative page models for built-in pages (JSON, diff, clipboard, windows).
//!
//! Builds plain `LauncherPage` view-model values from kernel state and host
//! supplied rows. Window handles are translated to opaque row ids by the shell
//! before rows reach this module.

use pipit_protocol::view::{
    ClipboardPayload, LauncherPage, LauncherPageBlock, PageActionItem, PageDiffLineItem,
    PageRowItem,
};

use super::clipboard::{
    clipboard_entry_matches, clipboard_full_preview, clipboard_inline_title,
    clipboard_needs_preview, clipboard_text_stats, clipboard_title, filter_allows_images,
    filter_terms, format_bytes,
};
use super::state::{KernelState, SearchBackend};

pub fn page_action(
    key: &str,
    label: &str,
    primary: bool,
    danger: bool,
    align_right: bool,
) -> PageActionItem {
    PageActionItem {
        key: key.to_owned(),
        label: label.to_owned(),
        primary,
        danger,
        align_right,
    }
}

pub fn json_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("format", "格式化", true, false, false),
        page_action("minify", "压缩", false, false, false),
        page_action("validate", "校验", false, false, false),
        page_action("escape", "转义", false, false, false),
        page_action("unescape", "去转义", false, false, false),
        page_action("pick_file", "读取文件", false, false, true),
        page_action("clear", "清空", false, false, true),
        page_action("copy", "复制结果", false, false, true),
    ]
}

pub fn diff_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("compare", "对比", true, false, false),
        page_action("pick_left", "读取原文", false, false, true),
        page_action("pick_right", "读取对比", false, false, true),
        page_action("clear", "清空", false, false, true),
        page_action("copy", "复制 Patch", false, false, true),
    ]
}

pub fn clipboard_page_actions(entry_count: usize, pinned_count: usize) -> Vec<PageActionItem> {
    if entry_count == 0 {
        return Vec::new();
    }
    let mut actions = Vec::new();
    if pinned_count > 0 {
        actions.push(page_action("unpin_all", "取消全部固定", false, false, true));
    }
    actions.push(page_action("clear", "清空历史", false, true, true));
    actions
}

fn clipboard_pinned_count(state: &KernelState) -> usize {
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    state
        .clipboard_entries
        .iter()
        .filter(|entry| {
            pinned_state.is_some_and(|catalog| catalog.is_clipboard_pinned(entry.sequence))
        })
        .count()
}

fn clipboard_summary(state: &KernelState) -> String {
    let text_count = state
        .clipboard_entries
        .iter()
        .filter(|entry| matches!(entry.payload, ClipboardPayload::Text { .. }))
        .count();
    let image_count = state.clipboard_entries.len() - text_count;
    let storage_label = if state.clipboard_persist {
        "已开启持久保存"
    } else {
        "仅内存 · 退出清空"
    };
    format!("{text_count} 条文本 · {image_count} 张图片 · {storage_label}")
}

fn clipboard_row_for(
    entry: &crate::commands::ClipboardEntry,
    pinned: bool,
    selected: bool,
) -> PageRowItem {
    match &entry.payload {
        ClipboardPayload::Text { text } => {
            let (chars, lines) = clipboard_text_stats(text);
            let previewable = clipboard_needs_preview(text);
            PageRowItem {
                id: entry.sequence,
                title: if previewable {
                    clipboard_title(text)
                } else {
                    clipboard_inline_title(text)
                },
                subtitle: if previewable {
                    format!("长文本 · {chars} 字符 · {lines} 行")
                } else {
                    format!("{chars} 字符 · {lines} 行")
                },
                icon_kind: "clipboard".to_owned(),
                icon_text: "剪".to_owned(),
                accent: 4,
                selected,
                pinned,
                previewable,
                icon: None,
            }
        }
        ClipboardPayload::Image(image) => {
            let size = format_bytes(image.bytes);
            PageRowItem {
                id: entry.sequence,
                title: format!("图片 {} × {}", image.width, image.height),
                subtitle: format!("图片 · {size}"),
                icon_kind: "clipboard".to_owned(),
                icon_text: "图".to_owned(),
                accent: 4,
                selected,
                pinned,
                previewable: true,
                icon: image.thumbnail.clone(),
            }
        }
    }
}

pub fn json_page(
    input: String,
    output: String,
    status: String,
    output_is_error: bool,
) -> LauncherPage {
    LauncherPage {
        kind: "json".to_owned(),
        title: "JSON 工具".to_owned(),
        subtitle: "本地处理 · 不上传内容 · 校验、格式化、压缩、转义与去转义".to_owned(),
        input_a: input,
        output,
        placeholder_a: "在此粘贴 JSON，或点击「读取文件」载入 UTF-8 文本…".to_owned(),
        status,
        note: "Ctrl+Enter 格式化".to_owned(),
        primary_key: "format".to_owned(),
        output_is_error,
        actions: json_page_actions(),
        ..LauncherPage::default()
    }
}

pub struct DiffViewData {
    pub lines: Vec<PageDiffLineItem>,
    pub added: usize,
    pub removed: usize,
}

pub fn diff_page(
    input_a: String,
    input_b: String,
    output: String,
    status: String,
    output_is_error: bool,
    diff: DiffViewData,
) -> LauncherPage {
    LauncherPage {
        kind: "diff".to_owned(),
        title: "文本 / 文件 Diff".to_owned(),
        subtitle: "git diff 统一差异视图 · 双栏行号 · 复制输出标准 patch".to_owned(),
        input_a,
        input_b,
        output,
        placeholder_a: "粘贴原始文本，或点击「读取原文」选择文件…".to_owned(),
        placeholder_b: "粘贴对比文本，或点击「读取对比」选择文件…".to_owned(),
        status,
        note: "Ctrl+Enter 对比".to_owned(),
        primary_key: "compare".to_owned(),
        output_is_error,
        actions: diff_page_actions(),
        diff_lines: diff.lines,
        diff_added: diff.added,
        diff_removed: diff.removed,
        ..LauncherPage::default()
    }
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub fn clipboard_page_model(
    state: &KernelState,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
) -> (LauncherPage, Option<u64>) {
    let terms = filter_terms(filter);
    let include_images = filter_allows_images(filter);
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    let mut matching = state
        .clipboard_entries
        .iter()
        .filter(|entry| clipboard_entry_matches(entry, &terms, include_images))
        .map(|entry| {
            (
                entry,
                pinned_state.is_some_and(|catalog| catalog.is_clipboard_pinned(entry.sequence)),
            )
        })
        .collect::<Vec<_>>();
    matching.sort_by_key(|(entry, pinned)| (!*pinned, std::cmp::Reverse(entry.sequence)));

    let effective_selected = selected
        .filter(|sequence| {
            matching
                .iter()
                .any(|(entry, _)| entry.sequence == *sequence)
        })
        .or_else(|| matching.first().map(|(entry, _)| entry.sequence));
    let selected_row = effective_selected
        .and_then(|sequence| {
            matching
                .iter()
                .position(|(entry, _)| entry.sequence == sequence)
        })
        .map_or(-1, |index| index as i32);
    let rows = matching
        .iter()
        .map(|(entry, pinned)| {
            clipboard_row_for(entry, *pinned, effective_selected == Some(entry.sequence))
        })
        .collect::<Vec<_>>();
    let (blocks, preview_image) = clipboard_page_blocks(&matching, effective_selected);
    let pinned_count = clipboard_pinned_count(state);
    let default_status = if state.clipboard_entries.is_empty() {
        "暂无记录 · 在任意应用复制文本或图片后会自动出现".to_owned()
    } else if filter.trim().is_empty() {
        format!("共 {} 条 · Enter 复制 · 右键固定或取消固定", rows.len())
    } else {
        format!("筛选到 {} 条", rows.len())
    };
    let page = LauncherPage {
        kind: "clipboard".to_owned(),
        title: "剪贴板历史".to_owned(),
        subtitle: clipboard_summary(state),
        filter: filter.to_owned(),
        placeholder_filter: "筛选剪贴板内容…".to_owned(),
        status: status
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(default_status),
        note: "Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".to_owned(),
        actions: clipboard_page_actions(state.clipboard_entries.len(), pinned_count),
        rows,
        blocks,
        preview_image,
        persist_enabled: state.clipboard_persist,
        selected_row,
        ..LauncherPage::default()
    };
    (page, effective_selected)
}

/// Inline 剪贴板 scope tab model: rich rows mirroring the kernel clipboard
/// results one-to-one (same order and length budget), plus summary/actions.
pub struct ClipboardTabModel {
    pub rows: Vec<PageRowItem>,
    pub persist_enabled: bool,
    pub actions: Vec<PageActionItem>,
    pub summary: String,
    pub has_history: bool,
}

pub fn clipboard_tab_model(
    state: &KernelState,
    results: &[crate::commands::SearchResult],
) -> ClipboardTabModel {
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    let selected_key = state.selected_key;
    let mut rows = Vec::new();
    for result in results {
        let crate::commands::Action::CopyClipboardEntry(sequence) = result.action else {
            continue;
        };
        let Some(entry) = state
            .clipboard_entries
            .iter()
            .find(|entry| entry.sequence == sequence)
        else {
            continue;
        };
        let pinned = pinned_state.is_some_and(|catalog| catalog.is_clipboard_pinned(sequence));
        rows.push(clipboard_row_for(
            entry,
            pinned,
            selected_key == Some(result.item.id),
        ));
    }
    let pinned_count = clipboard_pinned_count(state);
    ClipboardTabModel {
        rows,
        persist_enabled: state.clipboard_persist,
        actions: clipboard_page_actions(state.clipboard_entries.len(), pinned_count),
        summary: clipboard_summary(state),
        has_history: !state.clipboard_entries.is_empty(),
    }
}

/// Preview content for one clipboard entry (long text or image dialog).
pub fn clipboard_preview_for_entry(
    state: &KernelState,
    sequence: u64,
) -> (
    Vec<LauncherPageBlock>,
    Option<pipit_protocol::view::IconImage>,
    bool,
) {
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    let Some(entry) = state
        .clipboard_entries
        .iter()
        .find(|entry| entry.sequence == sequence)
    else {
        return (Vec::new(), None, false);
    };
    let pinned = pinned_state.is_some_and(|catalog| catalog.is_clipboard_pinned(sequence));
    let (blocks, preview_image) = clipboard_entry_blocks(entry, pinned);
    let has_image = preview_image.is_some();
    (blocks, preview_image, has_image)
}

fn clipboard_page_blocks(
    matching: &[(&crate::commands::ClipboardEntry, bool)],
    selected: Option<u64>,
) -> (
    Vec<LauncherPageBlock>,
    Option<pipit_protocol::view::IconImage>,
) {
    let Some((entry, pinned)) = matching
        .iter()
        .find(|(entry, _)| Some(entry.sequence) == selected)
    else {
        return (Vec::new(), None);
    };
    clipboard_entry_blocks(entry, *pinned)
}

fn clipboard_entry_blocks(
    entry: &crate::commands::ClipboardEntry,
    pinned: bool,
) -> (
    Vec<LauncherPageBlock>,
    Option<pipit_protocol::view::IconImage>,
) {
    let pinned_suffix = if pinned { " · 已固定" } else { "" };
    match &entry.payload {
        ClipboardPayload::Text { text } => {
            let (chars, lines) = clipboard_text_stats(text);
            (
                vec![
                    LauncherPageBlock {
                        kind: "key_value".to_owned(),
                        label: "摘要".to_owned(),
                        text: format!("{chars} 字符 · {lines} 行{pinned_suffix}"),
                        ..LauncherPageBlock::default()
                    },
                    LauncherPageBlock {
                        kind: "paragraph".to_owned(),
                        label: "全文预览".to_owned(),
                        text: clipboard_full_preview(text),
                        copyable: true,
                        ..LauncherPageBlock::default()
                    },
                ],
                None,
            )
        }
        ClipboardPayload::Image(image) => (
            vec![
                LauncherPageBlock {
                    kind: "key_value".to_owned(),
                    label: "尺寸".to_owned(),
                    text: format!("{} × {}", image.width, image.height),
                    ..LauncherPageBlock::default()
                },
                LauncherPageBlock {
                    kind: "key_value".to_owned(),
                    label: "大小".to_owned(),
                    text: format!("{}{pinned_suffix}", format_bytes(image.bytes)),
                    ..LauncherPageBlock::default()
                },
                LauncherPageBlock {
                    kind: "paragraph".to_owned(),
                    label: "说明".to_owned(),
                    text: "图片仅本地暂存，退出清空；按 Enter 复制回剪贴板。".to_owned(),
                    ..LauncherPageBlock::default()
                },
            ],
            image.thumbnail.clone(),
        ),
    }
}

/// One window row prepared by the shell: the OS window handle is encoded as an
/// opaque row id before it crosses into kernel code.
pub struct WindowRowView<'a> {
    pub id: u64,
    pub title: &'a str,
    pub process_name: &'a str,
}

pub fn windows_page_actions_for(window_access: bool) -> Vec<PageActionItem> {
    if !window_access {
        return vec![page_action(
            "accessibility",
            "打开辅助功能设置",
            true,
            false,
            true,
        )];
    }
    vec![
        page_action("maximize", "最大化", true, false, false),
        page_action("minimize", "最小化", false, false, false),
        page_action("restore", "恢复", false, false, false),
        page_action("left", "左半屏", false, false, false),
        page_action("right", "右半屏", false, false, false),
        page_action("top_left", "左上", false, false, false),
        page_action("top_right", "右上", false, false, false),
        page_action("topmost", "置顶", false, false, false),
        page_action("untopmost", "取消置顶", false, false, false),
        page_action("center", "居中", false, false, true),
    ]
}

pub fn windows_page_model_for_rows(
    windows: &[WindowRowView<'_>],
    total_windows: usize,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
    window_access: bool,
) -> (LauncherPage, Option<u64>) {
    let terms = filter
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let matching = windows
        .iter()
        .filter(|window| {
            let title = window.title.to_lowercase();
            let process = window.process_name.to_lowercase();
            terms
                .iter()
                .all(|term| title.contains(term) || process.contains(term))
        })
        .collect::<Vec<_>>();
    let effective_selected = selected
        .filter(|id| matching.iter().any(|window| window.id == *id))
        .or_else(|| matching.first().map(|window| window.id));
    let selected_row = effective_selected
        .and_then(|id| matching.iter().position(|window| window.id == id))
        .map_or(-1, |index| index as i32);
    let rows = matching
        .iter()
        .map(|window| {
            let title = if window.title.trim().is_empty() {
                "未命名窗口".to_owned()
            } else {
                truncate_chars(window.title.trim(), 90)
            };
            pipit_protocol::view::PageRowItem {
                id: window.id,
                title,
                subtitle: window.process_name.to_owned(),
                icon_kind: "window".to_owned(),
                icon_text: "窗".to_owned(),
                accent: 5,
                selected: effective_selected == Some(window.id),
                pinned: false,
                previewable: false,
                icon: None,
            }
        })
        .collect::<Vec<_>>();
    let default_status = if rows.is_empty() {
        "未检测到可管理窗口 · 打开应用后会自动刷新".to_owned()
    } else if filter.trim().is_empty() {
        format!("{} 个窗口 · Enter 切换 · 右键最大化", rows.len())
    } else {
        format!("筛选到 {} 个窗口", rows.len())
    };
    let default_status = if window_access {
        default_status
    } else {
        "当前可切换应用。分屏需在辅助功能中允许 Pipit，授权后重新打开此页。".into()
    };
    let page = LauncherPage {
        kind: "windows".to_owned(),
        title: "窗口管理".to_owned(),
        subtitle: format!(
            "首方内置原生插件 builtin.windows · {} 个可管理窗口",
            total_windows
        ),
        filter: filter.to_owned(),
        placeholder_filter: "筛选窗口标题或进程名…".to_owned(),
        status: status
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(default_status),
        note: "Enter 切换 · 右键最大化 · ↑↓ 选择".to_owned(),
        primary_key: "maximize".to_owned(),
        actions: windows_page_actions_for(window_access),
        rows,
        selected_row,
        ..LauncherPage::default()
    };
    (page, effective_selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Catalog;
    use crate::kernel::clipboard::{image_entry, text_entry};
    use crate::kernel::test_support::test_kernel_state;
    use pipit_protocol::view::ClipboardImageInfo;

    fn image_info() -> ClipboardImageInfo {
        ClipboardImageInfo {
            file: std::path::PathBuf::from("clipboard-images/1.png"),
            width: 640,
            height: 480,
            bytes: 1024,
            fingerprint: 7,
            thumbnail: Some(pipit_protocol::view::IconImage {
                width: 2,
                height: 2,
                rgba: vec![9u8; 16].into(),
            }),
        }
    }

    fn clipboard_state(persist: bool, pin_second: bool) -> KernelState {
        let mut state = test_kernel_state();
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        if pin_second {
            catalog.pin_clipboard(2);
        }
        let entries = vec![
            text_entry(3, "newest".into()),
            text_entry(2, "pinned".into()),
            image_entry(1, image_info()),
        ];
        catalog.set_clipboard_entries(entries.clone());
        state.backend = SearchBackend::Commands(Box::new(catalog));
        state.clipboard_persist = persist;
        state.clipboard_entries = entries;
        state
    }

    #[test]
    fn windows_page_actions_include_topmost_and_untopmost() {
        let actions = windows_page_actions_for(true);
        let keys: Vec<&str> = actions.iter().map(|action| action.key.as_str()).collect();
        assert!(keys.contains(&"topmost"), "{keys:?}");
        assert!(keys.contains(&"untopmost"), "{keys:?}");
        // Without accessibility permission macOS only shows the settings shortcut.
        let restricted_actions = windows_page_actions_for(false);
        let restricted: Vec<&str> = restricted_actions
            .iter()
            .map(|action| action.key.as_str())
            .collect();
        assert_eq!(restricted, ["accessibility"]);
    }

    #[test]
    fn clipboard_page_reports_storage_mode_order_pins_and_actions() {
        let state = clipboard_state(true, true);
        let (page, selected) = clipboard_page_model(&state, "", None, None);
        assert_eq!(selected, Some(2), "pinned entry sorts before newer entries");
        let titles: Vec<&str> = page.rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["pinned", "newest", "图片 640 × 480"]);
        assert!(page.rows[0].pinned);
        assert!(!page.rows[0].previewable);
        assert_eq!(page.rows[0].subtitle, "6 字符 · 1 行");
        assert!(page.rows[2].previewable);
        assert_eq!(page.rows[2].subtitle, "图片 · 1.0 KB");
        assert!(
            page.subtitle
                .contains("2 条文本 · 1 张图片 · 已开启持久保存")
        );
        assert!(page.persist_enabled);
        let action_keys: Vec<&str> = page
            .actions
            .iter()
            .map(|action| action.key.as_str())
            .collect();
        assert_eq!(action_keys, ["unpin_all", "clear"]);
        assert_eq!(page.blocks[0].text, "6 字符 · 1 行 · 已固定");
        assert!(page.preview_image.is_none());

        let (image_page, selected) = clipboard_page_model(&state, "", Some(1), None);
        assert_eq!(selected, Some(1));
        assert_eq!(
            image_page.preview_image,
            Some(image_info().thumbnail.unwrap())
        );
        let kinds: Vec<&str> = image_page
            .blocks
            .iter()
            .map(|block| block.kind.as_str())
            .collect();
        assert_eq!(kinds, ["key_value", "key_value", "paragraph"]);
    }

    #[test]
    fn clipboard_page_memory_mode_and_filtered_empty_state() {
        let state = clipboard_state(false, false);
        let (page, _) = clipboard_page_model(&state, "zzz-no-match", None, None);
        assert!(page.rows.is_empty());
        assert!(page.blocks.is_empty());
        assert!(page.preview_image.is_none());
        assert!(!page.persist_enabled);
        assert!(page.subtitle.contains("仅内存 · 退出清空"));
        let action_keys: Vec<&str> = page
            .actions
            .iter()
            .map(|action| action.key.as_str())
            .collect();
        assert_eq!(action_keys, ["clear"]);
    }

    #[test]
    fn clipboard_page_shows_short_text_inline_and_marks_long_text_previewable() {
        let mut state = test_kernel_state();
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        state.backend = SearchBackend::Commands(Box::new(catalog));
        let long = "长".repeat(crate::kernel::clipboard::SHORT_TEXT_MAX_CHARS + 1);
        state.clipboard_entries = vec![
            text_entry(2, "short line one\nshort line two".into()),
            text_entry(1, long),
        ];
        let (page, selected) = clipboard_page_model(&state, "", None, None);
        assert_eq!(selected, Some(2));
        assert_eq!(page.rows[0].title, "short line one ⏎ short line two");
        assert!(!page.rows[0].previewable);
        assert_eq!(page.rows[0].subtitle, "29 字符 · 2 行");
        assert!(page.rows[1].previewable);
        assert!(page.rows[1].subtitle.starts_with("长文本 · "));
        assert!(page.rows[1].title.ends_with('…'));
    }

    #[test]
    fn clipboard_tab_model_mirrors_kernel_results_and_builds_previews_on_demand() {
        let mut state = clipboard_state(true, true);
        let results = match &state.backend {
            SearchBackend::Commands(catalog) => catalog.clipboard_history_results("", 50),
            SearchBackend::Demo(_) => Vec::new(),
        };
        assert_eq!(results.len(), 3);
        state.selected_key = Some(results[0].item.id);
        let model = clipboard_tab_model(&state, &results);
        assert_eq!(model.rows.len(), results.len());
        assert!(model.persist_enabled);
        assert!(model.has_history);
        assert_eq!(model.summary, "2 条文本 · 1 张图片 · 已开启持久保存");
        assert_eq!(model.rows[0].title, "pinned");
        assert!(model.rows[0].selected);
        assert!(model.rows[0].pinned);
        assert!(model.rows[2].previewable);

        let (blocks, image, has_image) = clipboard_preview_for_entry(&state, 1);
        assert_eq!(blocks.len(), 3);
        assert!(image.is_some());
        assert!(has_image);
        let (blocks, image, has_image) = clipboard_preview_for_entry(&state, 2);
        assert_eq!(blocks.len(), 2);
        assert!(image.is_none());
        assert!(!has_image);
    }
}
