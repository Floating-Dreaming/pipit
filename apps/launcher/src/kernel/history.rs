//! Search history and frecency recording helpers.

use crate::commands::{Action, SearchResult};
use crate::search_history;

use super::state::KernelState;

pub(crate) fn record_successful_action(state: &mut KernelState, key: u64) {
    state.frecency.record(key);
    // 只记成功执行过的查询：只输入没回车的不记，剪贴板类查询由
    // search_history::normalize 拦掉，避免把剪贴板内容写进磁盘。
    if !state.settings.search_history_enabled {
        return;
    }
    let query = state.query.clone();
    let meta = state
        .current_results
        .iter()
        .find(|result| result.item.id == key)
        .and_then(history_meta_for_result);
    state.search_history.record_with_meta(&query, meta);
}

pub(crate) fn history_meta_for_result(
    result: &SearchResult,
) -> Option<search_history::HistoryMeta> {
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
