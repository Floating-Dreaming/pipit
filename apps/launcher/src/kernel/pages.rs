//! Declarative page models for built-in pages (JSON, diff, clipboard, windows).
//!
//! Builds plain `LauncherPage` view-model values from kernel state and host
//! supplied rows. Window handles are translated to opaque row ids by the shell
//! before rows reach this module.

use pipit_protocol::view::{LauncherPage, PageActionItem, PageDiffLineItem, PageRowItem};

use super::clipboard::{clipboard_preview, clipboard_text_stats};
use super::state::{KernelState, SearchBackend};

pub(crate) fn page_action(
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

pub(crate) fn json_page_actions() -> Vec<PageActionItem> {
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

pub(crate) fn diff_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("compare", "对比", true, false, false),
        page_action("pick_left", "读取原文", false, false, true),
        page_action("pick_right", "读取对比", false, false, true),
        page_action("clear", "清空", false, false, true),
        page_action("copy", "复制 Patch", false, false, true),
    ]
}

pub(crate) fn clipboard_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("unpin_all", "取消全部固定", false, false, true),
        page_action("clear", "清空历史", false, true, true),
    ]
}

pub(crate) fn json_page(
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

pub(crate) struct DiffViewData {
    pub(crate) lines: Vec<PageDiffLineItem>,
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

pub(crate) fn diff_page(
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

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub(crate) fn clipboard_page_model(
    state: &KernelState,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
) -> (LauncherPage, Option<u64>) {
    let terms = filter
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    let mut matching = state
        .clipboard_entries
        .iter()
        .filter(|entry| {
            let text = entry.text.to_lowercase();
            terms.iter().all(|term| text.contains(term))
        })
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
            let (chars, lines) = clipboard_text_stats(&entry.text);
            let subtitle = if *pinned {
                format!("固定 · {chars} 字符 · {lines} 行")
            } else {
                format!("{chars} 字符 · {lines} 行")
            };
            PageRowItem {
                id: entry.sequence,
                title: clipboard_preview(&entry.text),
                subtitle,
                icon_kind: "clipboard".to_owned(),
                icon_text: "剪".to_owned(),
                accent: 4,
                selected: effective_selected == Some(entry.sequence),
                pinned: *pinned,
                icon: None,
            }
        })
        .collect::<Vec<_>>();
    let default_status = if state.clipboard_entries.is_empty() {
        "暂无记录 · 在任意应用复制文本后会自动出现".to_owned()
    } else if filter.trim().is_empty() {
        format!("共 {} 条 · Enter 复制 · 右键固定或取消固定", rows.len())
    } else {
        format!("筛选到 {} 条", rows.len())
    };
    let page = LauncherPage {
        kind: "clipboard".to_owned(),
        title: "剪贴板历史".to_owned(),
        subtitle: format!(
            "内置剪贴板插件 · {} 条文本记录",
            state.clipboard_entries.len()
        ),
        filter: filter.to_owned(),
        placeholder_filter: "筛选剪贴板内容…".to_owned(),
        status: status
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(default_status),
        note: "Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".to_owned(),
        actions: clipboard_page_actions(),
        rows,
        selected_row,
        ..LauncherPage::default()
    };
    (page, effective_selected)
}

/// One window row prepared by the shell: the OS window handle is encoded as an
/// opaque row id before it crosses into kernel code.
pub(crate) struct WindowRowView<'a> {
    pub(crate) id: u64,
    pub(crate) title: &'a str,
    pub(crate) process_name: &'a str,
}

pub(crate) fn windows_page_actions_for(window_access: bool) -> Vec<PageActionItem> {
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
        page_action("center", "居中", false, false, true),
    ]
}

pub(crate) fn windows_page_model_for_rows(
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
