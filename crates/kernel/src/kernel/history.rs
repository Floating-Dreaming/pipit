//! Search history and frecency recording helpers.

use crate::commands::{Action, SearchResult};
use crate::search_history;

use super::state::KernelState;

pub fn record_successful_action(state: &mut KernelState, key: u64) {
    state.frecency.record(key);
    // 只记成功执行过的查询：只输入没回车的不记，剪贴板类查询由
    // search_history::normalize 拦掉，避免把剪贴板内容写进磁盘。
    if !state.settings.search_history_enabled {
        return;
    }
    // 记录最终选中结果的展示标题（例如输入 `he` 选中 `health` 时记 `health`）；
    // 找不到对应结果或标题为空时才回退到用户输入的查询。
    let selected = state
        .current_results
        .iter()
        .find(|result| result.item.id == key);
    // 剪贴板结果的标题就是剪贴板内容本身（文本首行）或「图片 W×H」，
    // 选中这类结果时整条跳过记录，避免剪贴板内容进入 search-history。
    if selected.is_some_and(is_clipboard_result) {
        return;
    }
    let selected_title = selected
        .map(|result| result.item.title.trim())
        .filter(|title| !title.is_empty())
        .map(str::to_owned);
    let meta = selected.and_then(history_meta_for_result);
    let query = selected_title.unwrap_or_else(|| state.query.clone());
    state.search_history.record_with_meta(&query, meta);
}

/// 是否为剪贴板相关结果（文本/图片条目的标题均来自剪贴板内容）。
fn is_clipboard_result(result: &SearchResult) -> bool {
    result.item.group == "剪贴板"
        || matches!(
            result.action,
            Action::CopyClipboardEntry(_)
                | Action::PinClipboardEntry(_)
                | Action::RemoveClipboardEntry(_)
        )
}

pub fn history_meta_for_result(result: &SearchResult) -> Option<search_history::HistoryMeta> {
    let item = &result.item;
    let kind_label = match item.group.as_str() {
        "应用" => "应用",
        "文件" => "文件",
        "文件夹" => "文件夹",
        "文件内容" | "路径" => {
            if matches!(&result.action, Action::OpenPath(path) if path.is_dir()) {
                "文件夹"
            } else {
                "文件"
            }
        }
        "网页" | "快捷链接" => "网页",
        "插件" => "插件",
        "开发工具" | "转换" => "工具",
        "计算" => "计算",
        "换算" => "换算",
        "窗口" | "窗口管理" => "窗口",
        "剪贴板" => "剪贴板",
        "进程" => "进程",
        "系统设置" => "系统设置",
        "Pipit" => "软件设置",
        _ => "命令",
    };
    let target_path = match &result.action {
        Action::OpenPath(path)
        | Action::OpenPathNewInstance(path)
        | Action::OpenPathAsAdmin(path)
        | Action::OpenPathInTerminal(path)
        | Action::RevealPath(path) => {
            let text = path.to_string_lossy().into_owned();
            (path.is_absolute() && !text.chars().any(char::is_control)).then_some(text)
        }
        _ => None,
    };
    let icon_kind = if item.icon_kind.trim().is_empty() {
        "history"
    } else {
        item.icon_kind.as_str()
    };
    let icon_text = if item.icon_text.trim().is_empty() {
        item.title
            .chars()
            .next()
            .map(|character| character.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "史".to_owned())
    } else {
        item.icon_text.clone()
    };
    Some(search_history::HistoryMeta {
        kind_label: kind_label.to_owned(),
        icon_kind: icon_kind.to_owned(),
        icon_text,
        accent: item.accent,
        group_label: item.group.clone(),
        target_path,
    })
}

#[cfg(test)]
#[path = "tests/history.rs"]
mod tests;
