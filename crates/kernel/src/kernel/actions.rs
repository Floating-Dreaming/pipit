//! Action resolution: host action option lists, action panel pagination and
//! context-action collection. Returns declarative options/panels; the shell
//! executes the resolved `Action` effects and applies view updates.

use pipit_protocol::view::UiAction;

use crate::commands::{Action, SearchResult, WindowLayout};
use crate::context_actions::{self, ActionPagePlan, ContextActionChoice, HostContextTarget};

use super::state::{ActionKind, ActionOption, ActionPanelState, KernelState, SearchBackend};

pub fn action_option(
    title: &str,
    subtitle: impl Into<String>,
    icon_text: &str,
    accent: u8,
    kind: ActionKind,
) -> ActionOption {
    let icon_kind = match title {
        "打开" | "打开链接" | "新开实例" => "app",
        "在资源管理器中显示" | "在访达中显示" => "folder",
        "在终端中打开所在位置" => "command",
        "以管理员身份运行" => "settings",
        "移到回收站" | "删除这一条" | "结束进程" => "power",
        "生成二维码" => "qr",
        "切换到窗口" | "最大化窗口" | "最小化窗口" | "左半屏" | "右半屏" | "左上分屏"
        | "右上分屏" | "窗口居中" | "窗口置顶" | "取消置顶" => "window",
        _ => "clipboard",
    };
    ActionOption {
        ui: UiAction {
            title: title.to_owned(),
            subtitle: subtitle.into(),
            icon_text: icon_text.to_owned(),
            icon_kind: icon_kind.to_owned(),
            accent,
        },
        kind,
    }
}

pub fn host_action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    let item = &result.item;
    let mut options = Vec::new();
    match &result.action {
        Action::FillSearchQuery(query) => {
            options.push(action_option(
                "填入搜索框",
                format!("搜索“{query}”"),
                "填",
                4,
                ActionKind::Primary(Action::FillSearchQuery(query.clone())),
            ));
            options.push(action_option(
                "删除这条搜索记录",
                "从建议和最近记录中移除",
                "删",
                1,
                ActionKind::Primary(Action::DeleteSearchHistory(query.clone())),
            ));
        }
        Action::DeleteSearchHistory(query) => {
            options.push(action_option(
                "删除这条搜索记录",
                format!("移除“{query}”"),
                "删",
                1,
                ActionKind::Primary(Action::DeleteSearchHistory(query.clone())),
            ));
        }
        Action::OpenPath(path) => {
            let path_text = path.to_string_lossy().into_owned();
            let shell_app = crate::commands::is_shell_app_path(path);
            options.push(action_option(
                "打开",
                path_text.clone(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            if !shell_app {
                options.push(action_option(
                    if cfg!(target_os = "macos") {
                        "在访达中显示"
                    } else {
                        "在资源管理器中显示"
                    },
                    "选中该文件或文件夹",
                    "显",
                    1,
                    ActionKind::Secondary(result.action.clone()),
                ));
                options.push(action_option(
                    "复制路径",
                    path_text.clone(),
                    "路",
                    2,
                    ActionKind::Primary(Action::CopyText(path_text.clone())),
                ));
            }
            options.push(action_option(
                "复制名称",
                item.title.clone(),
                "名",
                3,
                ActionKind::Primary(Action::CopyText(item.title.clone())),
            ));
            if item.group == "应用" && !cfg!(target_os = "macos") && !shell_app {
                options.push(action_option(
                    "新开实例",
                    "忽略已有窗口，重新启动应用",
                    "新",
                    4,
                    ActionKind::Primary(Action::OpenPathNewInstance(path.clone())),
                ));
            }
            if item.group != "应用" {
                options.push(action_option(
                    "在终端中打开所在位置",
                    path.parent().unwrap_or(path).display().to_string(),
                    "终",
                    4,
                    ActionKind::Primary(Action::OpenPathInTerminal(path.clone())),
                ));
                #[cfg(not(target_os = "macos"))]
                options.push(action_option(
                    "移到回收站",
                    "可稍后从回收站恢复",
                    "删",
                    1,
                    ActionKind::Primary(Action::MoveToRecycleBin(path.clone())),
                ));
            }
            if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            {
                options.push(action_option(
                    "以管理员身份运行",
                    path_text,
                    "管",
                    0,
                    ActionKind::Primary(Action::OpenPathAsAdmin(path.clone())),
                ));
            }
        }
        Action::Launch(program) => {
            options.push(action_option(
                "打开",
                (*program).to_owned(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制启动命令",
                (*program).to_owned(),
                "复",
                2,
                ActionKind::Primary(Action::CopyText((*program).to_owned())),
            ));
        }
        Action::OpenUri(uri) => {
            options.push(action_option(
                "打开链接",
                uri.clone(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制链接",
                uri.clone(),
                "链",
                2,
                ActionKind::Primary(Action::CopyText(uri.clone())),
            ));
            if uri.len() <= 4 * 1024 {
                options.push(action_option(
                    "生成二维码",
                    "使用本机网页打开二维码",
                    "码",
                    4,
                    ActionKind::Primary(Action::ShowQrCode(uri.clone())),
                ));
            }
        }
        Action::CopyText(text) => {
            let preview = text
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(72)
                .collect::<String>();
            options.push(action_option(
                "复制",
                preview,
                "复",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            if text.len() <= 16 * 1024 && !text.contains('\n') {
                options.push(action_option(
                    "生成二维码",
                    "使用本机网页打开二维码",
                    "码",
                    4,
                    ActionKind::Primary(Action::ShowQrCode(text.clone())),
                ));
            }
        }
        Action::CopyClipboardEntry(sequence) => {
            options.push(action_option(
                "复制到剪贴板",
                item.title.clone(),
                "复",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "固定条目",
                "固定在剪贴板历史顶部",
                "钉",
                2,
                ActionKind::Primary(Action::PinClipboardEntry(*sequence)),
            ));
            options.push(action_option(
                "删除这一条",
                "从历史中移除，不影响系统剪贴板",
                "删",
                1,
                ActionKind::Primary(Action::RemoveClipboardEntry(*sequence)),
            ));
        }
        Action::FocusWindow(hwnd) => {
            options.push(action_option(
                "切换到窗口",
                item.title.clone(),
                "切",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            for (title, subtitle, icon_text, accent, layout) in [
                (
                    "窗口置顶",
                    "保持在其它窗口上方",
                    "顶",
                    2,
                    WindowLayout::Topmost,
                ),
                (
                    "取消置顶",
                    "恢复普通窗口层级",
                    "降",
                    4,
                    WindowLayout::UnpinTopmost,
                ),
                (
                    "最大化窗口",
                    "铺满当前屏幕",
                    "大",
                    1,
                    WindowLayout::Maximize,
                ),
                ("左半屏", "贴靠到屏幕左侧", "左", 2, WindowLayout::Left),
                ("右半屏", "贴靠到屏幕右侧", "右", 2, WindowLayout::Right),
                (
                    "左上分屏",
                    "贴靠到屏幕左上象限",
                    "↖",
                    2,
                    WindowLayout::TopLeft,
                ),
                (
                    "右上分屏",
                    "贴靠到屏幕右上象限",
                    "↗",
                    2,
                    WindowLayout::TopRight,
                ),
                (
                    "窗口居中",
                    "在当前显示器居中",
                    "中",
                    4,
                    WindowLayout::Center,
                ),
            ] {
                options.push(action_option(
                    title,
                    subtitle,
                    icon_text,
                    accent,
                    ActionKind::Primary(Action::Layout(*hwnd, layout)),
                ));
            }
        }
        Action::TerminateProcess { pid, name } => {
            options.push(action_option(
                "结束进程",
                format!("{name} ({pid})"),
                "结",
                1,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制进程名",
                name.clone(),
                "复",
                2,
                ActionKind::Primary(Action::CopyText(name.clone())),
            ));
            options.push(action_option(
                "复制 PID",
                pid.to_string(),
                "号",
                2,
                ActionKind::Primary(Action::CopyText(pid.to_string())),
            ));
            if let Some(path) = pipit_processes::image_path(*pid) {
                options.push(action_option(
                    if cfg!(target_os = "macos") {
                        "在访达中显示"
                    } else {
                        "在资源管理器中显示"
                    },
                    path.display().to_string(),
                    "显",
                    4,
                    ActionKind::Primary(Action::RevealPath(path)),
                ));
            }
        }
        _ => {
            options.push(action_option(
                "执行",
                item.subtitle.clone(),
                "行",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
        }
    }
    if !matches!(result.action, Action::CopyText(_)) {
        options.push(action_option(
            "复制标题",
            item.title.clone(),
            "题",
            3,
            ActionKind::Primary(Action::CopyText(item.title.clone())),
        ));
    }
    options
}

pub fn context_action_option(choice: &ContextActionChoice) -> ActionOption {
    let snapshot = choice.snapshot.clone();
    ActionOption {
        ui: UiAction {
            title: snapshot.action.label.clone(),
            subtitle: snapshot.plugin_name.clone(),
            icon_text: choice.icon_text.clone(),
            icon_kind: choice.icon_kind.clone(),
            accent: choice.accent,
        },
        kind: ActionKind::Context(Box::new(snapshot)),
    }
}

pub fn secondary_action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    result
        .secondary_actions
        .iter()
        .map(|(label, sec_action)| {
            action_option(
                label,
                "插件辅助动作",
                "插",
                4,
                ActionKind::Primary(sec_action.clone()),
            )
        })
        .collect()
}

#[cfg(test)]
pub fn action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    action_options_for_panel(result, &[], false)
}

/// Fixed action-panel order: host actions (including copy title), then plugin
/// context actions, then the host "查看详情" entry for V5 dynamic results that
/// carry a detail, then the result's existing secondary actions.
pub fn action_options_for_panel(
    result: &SearchResult,
    context_choices: &[ContextActionChoice],
    has_dynamic_detail: bool,
) -> Vec<ActionOption> {
    let mut options = host_action_options_for(result);
    options.extend(context_choices.iter().map(context_action_option));
    if has_dynamic_detail {
        options.push(action_option(
            "查看详情",
            result.item.title.clone(),
            "详",
            4,
            ActionKind::Primary(Action::OpenDynamicDetail {
                plugin_id: result.plugin_id.clone().unwrap_or_default(),
                result_key: result.item.id,
            }),
        ));
    }
    options.extend(secondary_action_options_for(result));
    options
}

pub fn paginated_action_options(
    all_options: &[ActionOption],
    requested_page: usize,
) -> (Vec<ActionOption>, ActionPagePlan) {
    let plan = context_actions::action_page_plan(all_options.len(), requested_page);
    let mut options = all_options[plan.start..plan.end].to_vec();
    if plan.remaining > 0 {
        options.push(action_option(
            &format!("更多操作（{}）…", plan.remaining),
            "下一页",
            "更",
            4,
            ActionKind::PageNext,
        ));
    }
    if plan.has_previous {
        options.push(action_option(
            "返回",
            "上一页",
            "返",
            1,
            ActionKind::PageBack,
        ));
    }
    (options, plan)
}

pub fn host_context_target_for_state(
    state: &KernelState,
    result: &SearchResult,
) -> Option<HostContextTarget> {
    if result.plugin_id.is_some() {
        return None;
    }
    match &state.backend {
        SearchBackend::Commands(catalog) => catalog.host_context_target_for(result),
        SearchBackend::Demo(_) => None,
    }
}

pub fn collect_context_choices_for_state(
    state: &KernelState,
    result: &SearchResult,
) -> (Option<HostContextTarget>, Vec<ContextActionChoice>) {
    let target = host_context_target_for_state(state, result)
        .filter(|target| target.result_key == result.item.id);
    let choices = match &target {
        Some(target) => {
            context_actions::collect_context_actions_for_host(target, &state.installed_plugins)
        }
        None => Vec::new(),
    };
    (target, choices)
}

pub fn take_action_panel(
    action_options: &mut Vec<ActionOption>,
    action_panel: &mut Option<ActionPanelState>,
) -> bool {
    let had_panel = action_panel.is_some() || !action_options.is_empty();
    action_options.clear();
    action_options.shrink_to_fit();
    *action_panel = None;
    had_panel
}

pub fn clear_action_panel(state: &mut KernelState) -> bool {
    take_action_panel(&mut state.action_options, &mut state.action_panel)
}

pub fn should_close_action_overlay(had_panel: bool, actions_open: bool) -> bool {
    had_panel && actions_open
}

pub fn select_result_key(
    selected_key: &mut Option<u64>,
    action_options: &mut Vec<ActionOption>,
    action_panel: &mut Option<ActionPanelState>,
    key: u64,
) -> bool {
    *selected_key = Some(key);
    take_action_panel(action_options, action_panel)
}

pub fn select_result_in_state(state: &mut KernelState, key: u64) -> bool {
    let KernelState {
        selected_key,
        action_options,
        action_panel,
        ..
    } = state;
    select_result_key(selected_key, action_options, action_panel, key)
}

#[cfg(test)]
#[path = "tests/actions.rs"]
mod tests;
