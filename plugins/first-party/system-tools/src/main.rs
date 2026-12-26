pub mod catalog;

use pipit_plugin_sdk::{ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest, host};
use serde::{Deserialize, Serialize};

const MAX_WINDOWS: u16 = 200;
const MAX_PROCESSES: u16 = 800;

#[derive(Default)]
struct SystemToolsPlugin;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ActionReference {
    Focus { hwnd: i64, title: String },
    Layout { action: String },
    Terminate { pid: u32, name: String },
    Settings { uri: String },
    System { action: String },
}

impl PipitPlugin for SystemToolsPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let needle = req.query.trim().to_lowercase();
        let limit = usize::from(req.limit.clamp(1, 50));
        match req.scope_id.as_str() {
            "windows" => window_items(&needle, limit),
            "layouts" => layout_items(&needle, limit),
            "processes" => process_items(&needle, limit),
            "settings" => settings_items(&needle, limit),
            "power" => power_items(&needle, limit),
            _ => Vec::new(),
        }
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let reference: ActionReference = match serde_json::from_str(&req.argument) {
            Ok(reference) => reference,
            Err(error) => return failure(format!("系统工具参数无效：{error}")),
        };
        let result = dispatch(&req.command_id, reference, &NativeHost);
        match result {
            Ok(status) => ActionResponse {
                status,
                ..ActionResponse::default()
            },
            Err(error) => failure(error),
        }
    }
}

trait SystemHost {
    fn control_window(
        &self,
        hwnd: i64,
        expected_title: &str,
        action: host::WindowAction,
    ) -> Result<(), String>;
    fn terminate_process(&self, pid: u32, expected_name: &str) -> Result<(), String>;
    fn system_action(
        &self,
        action: host::SystemAction,
        parameter: Option<&str>,
    ) -> Result<(), String>;
}

struct NativeHost;

impl SystemHost for NativeHost {
    fn control_window(
        &self,
        hwnd: i64,
        expected_title: &str,
        action: host::WindowAction,
    ) -> Result<(), String> {
        host::control_window(hwnd, expected_title, action)
    }

    fn terminate_process(&self, pid: u32, expected_name: &str) -> Result<(), String> {
        host::terminate_process(pid, expected_name)
    }

    fn system_action(
        &self,
        action: host::SystemAction,
        parameter: Option<&str>,
    ) -> Result<(), String> {
        host::system_action(action, parameter)
    }
}

fn dispatch(
    command_id: &str,
    reference: ActionReference,
    system: &impl SystemHost,
) -> Result<String, String> {
    match (command_id, reference) {
        ("focus", ActionReference::Focus { hwnd, title }) => system
            .control_window(hwnd, &title, host::WindowAction::Focus)
            .map(|()| "已切换到目标窗口".to_owned()),
        ("layout", ActionReference::Layout { action }) => apply_layout(&action, system),
        ("terminate", ActionReference::Terminate { pid, name }) => system
            .terminate_process(pid, &name)
            .map(|()| format!("已结束 {name}")),
        ("settings", ActionReference::Settings { uri }) => system
            .system_action(host::SystemAction::Settings, Some(&uri))
            .map(|()| "已打开系统设置页".to_owned()),
        ("system", ActionReference::System { action }) => apply_system_action(&action, system),
        _ => Err("命令类型与参数不匹配".to_owned()),
    }
}

fn window_items(needle: &str, limit: usize) -> Vec<QueryItem> {
    let Ok(windows) = host::list_windows(MAX_WINDOWS) else {
        return Vec::new();
    };
    windows
        .into_iter()
        .filter(|window| {
            needle.is_empty()
                || window.title.to_lowercase().contains(needle)
                || window.process_name.to_lowercase().contains(needle)
                || window.pid.to_string().contains(needle)
        })
        .take(limit)
        .filter_map(|window| {
            action_item(
                &format!("window:{}", window.hwnd),
                window.title.clone(),
                format!("{} · PID {}", window.process_name, window.pid),
                "focus",
                &ActionReference::Focus {
                    hwnd: window.hwnd,
                    title: window.title,
                },
            )
            .ok()
        })
        .collect()
}

fn layout_items(needle: &str, limit: usize) -> Vec<QueryItem> {
    const LAYOUTS: &[(&str, &str, &[&str])] = &[
        ("left", "贴靠到左侧", &["left", "左", "左半屏", "分屏"]),
        ("right", "贴靠到右侧", &["right", "右", "右半屏", "分屏"]),
        ("top_left", "贴靠到左上", &["top left", "左上", "左上角"]),
        ("top_right", "贴靠到右上", &["top right", "右上", "右上角"]),
        ("maximize", "最大化", &["maximize", "最大", "最大化"]),
        ("minimize", "最小化", &["minimize", "最小", "最小化"]),
        ("restore", "还原窗口", &["restore", "还原", "恢复"]),
        ("center", "窗口居中", &["center", "居中", "中心"]),
    ];
    LAYOUTS
        .iter()
        .filter(|(action, title, keywords)| {
            needle.is_empty()
                || action.contains(needle)
                || title.to_lowercase().contains(needle)
                || keywords.iter().any(|keyword| keyword.contains(needle))
        })
        .take(limit)
        .filter_map(|(action, title, _)| {
            action_item(
                &format!("layout:{action}"),
                (*title).to_owned(),
                "作用于打开 Pipit 前最后使用的窗口".to_owned(),
                "layout",
                &ActionReference::Layout {
                    action: (*action).to_owned(),
                },
            )
            .ok()
        })
        .collect()
}

fn process_items(needle: &str, limit: usize) -> Vec<QueryItem> {
    let Ok(processes) = host::list_processes(MAX_PROCESSES) else {
        return Vec::new();
    };
    processes
        .into_iter()
        .filter(|process| {
            needle.is_empty()
                || process.name.to_lowercase().contains(needle)
                || process.pid.to_string().contains(needle)
        })
        .take(limit)
        .filter_map(|process| {
            action_item(
                &format!("process:{}", process.pid),
                process.name.clone(),
                format!("PID {} · 回车后由 Pipit 确认结束", process.pid),
                "terminate",
                &ActionReference::Terminate {
                    pid: process.pid,
                    name: process.name,
                },
            )
            .ok()
        })
        .collect()
}

fn settings_items(needle: &str, limit: usize) -> Vec<QueryItem> {
    let Some(plugin) = catalog::active() else {
        return Vec::new();
    };
    plugin
        .settings
        .iter()
        .filter(|setting| {
            needle.is_empty()
                || setting.title.to_lowercase().contains(needle)
                || setting.subtitle.to_lowercase().contains(needle)
                || setting
                    .keywords
                    .iter()
                    .any(|keyword| keyword.to_lowercase().contains(needle))
        })
        .take(limit)
        .filter_map(|setting| {
            action_item(
                &format!("setting:{}", setting.id),
                setting.title.to_owned(),
                setting.subtitle.to_owned(),
                "settings",
                &ActionReference::Settings {
                    uri: setting.uri.to_owned(),
                },
            )
            .ok()
        })
        .collect()
}

fn power_items(needle: &str, limit: usize) -> Vec<QueryItem> {
    const ACTIONS: &[(&str, &str, &str, &[&str])] = &[
        (
            "lock",
            "锁定工作站",
            "立即锁定当前 Windows 会话",
            &["lock", "锁屏", "锁定", "suoping"],
        ),
        (
            "recycle_bin",
            "打开回收站",
            "打开当前用户的回收站",
            &["recycle", "回收站", "hsz"],
        ),
        (
            "empty_recycle_bin",
            "清空回收站",
            "确认后永久清空当前用户的回收站",
            &["empty recycle", "清空回收站", "永久删除"],
        ),
        (
            "sleep",
            "睡眠",
            "确认后让电脑进入睡眠状态",
            &["sleep", "睡眠", "sp"],
        ),
        (
            "restart",
            "重新启动",
            "确认后立即重启电脑",
            &["restart", "reboot", "重启", "cq"],
        ),
        (
            "shutdown",
            "关机",
            "确认后立即关闭电脑",
            &["shutdown", "power off", "关机", "gj"],
        ),
        (
            "logoff",
            "注销",
            "确认后注销当前用户",
            &["log off", "logout", "sign out", "注销"],
        ),
    ];
    ACTIONS
        .iter()
        .filter(|(action, title, _, keywords)| {
            needle.is_empty()
                || action.contains(needle)
                || title.to_lowercase().contains(needle)
                || keywords.iter().any(|keyword| keyword.contains(needle))
        })
        .take(limit)
        .filter_map(|(action, title, subtitle, _)| {
            action_item(
                &format!("power:{action}"),
                (*title).to_owned(),
                (*subtitle).to_owned(),
                "system",
                &ActionReference::System {
                    action: (*action).to_owned(),
                },
            )
            .ok()
        })
        .collect()
}

fn action_item(
    id: &str,
    title: String,
    subtitle: String,
    command_id: &str,
    reference: &ActionReference,
) -> Result<QueryItem, serde_json::Error> {
    Ok(QueryItem {
        id: id.to_owned(),
        title,
        subtitle,
        icon_kind: "system".to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: command_id.to_owned(),
        action_argument: serde_json::to_string(reference)?,
        secondary_actions: Vec::new(),
        detail: None,
    })
}

fn apply_layout(action: &str, system: &impl SystemHost) -> Result<String, String> {
    let action = match action {
        "left" => host::WindowAction::SnapLeft,
        "right" => host::WindowAction::SnapRight,
        "top_left" => host::WindowAction::SnapTopLeft,
        "top_right" => host::WindowAction::SnapTopRight,
        "maximize" => host::WindowAction::Maximize,
        "minimize" => host::WindowAction::Minimize,
        "restore" => host::WindowAction::Restore,
        "center" => host::WindowAction::Center,
        _ => return Err("未知的窗口布局".to_owned()),
    };
    system
        .control_window(0, "", action)
        .map(|()| "已调整目标窗口布局".to_owned())
}

fn apply_system_action(action: &str, system: &impl SystemHost) -> Result<String, String> {
    let (action, status) = match action {
        "lock" => (host::SystemAction::Lock, "已锁定工作站"),
        "recycle_bin" => (host::SystemAction::RecycleBin, "已打开回收站"),
        "empty_recycle_bin" => (host::SystemAction::EmptyRecycleBin, "回收站已清空"),
        "sleep" => (host::SystemAction::Sleep, "已将电脑置于睡眠状态"),
        "restart" => (host::SystemAction::Restart, "已请求重新启动"),
        "shutdown" => (host::SystemAction::Shutdown, "已请求关机"),
        "logoff" => (host::SystemAction::LogOff, "已请求注销"),
        _ => return Err("未知的系统动作".to_owned()),
    };
    system
        .system_action(action, None)
        .map(|()| status.to_owned())
}

fn failure(status: String) -> ActionResponse {
    ActionResponse {
        status,
        ..ActionResponse::default()
    }
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<SystemToolsPlugin>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum HostCall {
        ControlWindow {
            hwnd: i64,
            expected_title: String,
            action: host::WindowAction,
        },
        TerminateProcess {
            pid: u32,
            expected_name: String,
        },
        SystemAction {
            action: host::SystemAction,
            parameter: Option<String>,
        },
    }

    #[derive(Default)]
    struct MockHost {
        calls: RefCell<Vec<HostCall>>,
    }

    impl MockHost {
        fn calls(&self) -> Vec<HostCall> {
            self.calls.borrow().clone()
        }
    }

    impl SystemHost for MockHost {
        fn control_window(
            &self,
            hwnd: i64,
            expected_title: &str,
            action: host::WindowAction,
        ) -> Result<(), String> {
            self.calls.borrow_mut().push(HostCall::ControlWindow {
                hwnd,
                expected_title: expected_title.to_owned(),
                action,
            });
            Ok(())
        }

        fn terminate_process(&self, pid: u32, expected_name: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(HostCall::TerminateProcess {
                pid,
                expected_name: expected_name.to_owned(),
            });
            Ok(())
        }

        fn system_action(
            &self,
            action: host::SystemAction,
            parameter: Option<&str>,
        ) -> Result<(), String> {
            self.calls.borrow_mut().push(HostCall::SystemAction {
                action,
                parameter: parameter.map(str::to_owned),
            });
            Ok(())
        }
    }

    #[test]
    fn action_references_round_trip_as_tagged_json() {
        let reference = ActionReference::Terminate {
            pid: 42,
            name: "demo.exe".into(),
        };
        let encoded = serde_json::to_string(&reference).unwrap();
        let decoded: ActionReference = serde_json::from_str(&encoded).unwrap();
        assert!(matches!(
            decoded,
            ActionReference::Terminate { pid: 42, .. }
        ));
    }

    #[test]
    fn pure_catalogs_are_searchable_without_host_calls() {
        let layouts = layout_items("左上", 10);
        assert_eq!(layouts.len(), 1);
        assert_eq!(layouts[0].action_value, "layout");

        let actions = power_items("清空回收站", 10);
        assert_eq!(actions.len(), 1);
        let parsed: ActionReference = serde_json::from_str(&actions[0].action_argument).unwrap();
        assert!(matches!(
            parsed,
            ActionReference::System { action } if action == "empty_recycle_bin"
        ));
    }

    #[test]
    fn settings_use_the_platform_injected_catalog() {
        let settings = settings_items("", 50);
        if catalog::active().is_some() {
            assert!(!settings.is_empty());
            assert!(settings.len() <= 50);
            assert!(settings.iter().all(|item| item.action_value == "settings"));
        } else {
            assert!(settings.is_empty());
        }
    }

    #[test]
    fn manifest_settings_scope_answers_every_catalog_page() {
        let manifest = include_str!("../manifest.pipit");
        assert!(manifest.contains("[scope.settings]"));
        for scope in ["windows", "layouts", "processes", "settings", "power"] {
            assert!(
                manifest.contains(&format!("[scope.{scope}]")),
                "manifest must declare scope {scope}"
            );
        }
        let Some(active) = catalog::active() else {
            return;
        };
        let mut plugin = SystemToolsPlugin;
        let all = plugin.query(QueryRequest {
            scope_id: "settings".into(),
            query: String::new(),
            limit: 50,
        });
        assert_eq!(all.len(), active.settings.len().min(50));
        assert!(
            all.iter()
                .all(|item| item.action_kind == "plugin_command"
                    && item.action_value == "settings")
        );

        // Every catalog page keeps its stable id and URI in the plugin
        // response, and remains reachable through the manifest scope.
        let first = active.settings[0];
        let by_title = plugin.query(QueryRequest {
            scope_id: "settings".into(),
            query: first.title.to_lowercase(),
            limit: 50,
        });
        assert!(
            by_title.iter().any(|item| {
                item.id == format!("setting:{}", first.id)
                    && item.title == first.title
                    && item.subtitle == first.subtitle
                    && matches!(
                        serde_json::from_str::<ActionReference>(&item.action_argument),
                        Ok(ActionReference::Settings { uri }) if uri == first.uri
                    )
            }),
            "plugin must return the same title, subtitle and URI as the catalog"
        );

        // Every catalog page is answered by its own title with the same
        // stable id, subtitle and URI as the host-included catalog.
        for setting in active.settings {
            let items = plugin.query(QueryRequest {
                scope_id: "settings".into(),
                query: setting.title.to_lowercase(),
                limit: 50,
            });
            let item = items
                .iter()
                .find(|item| item.id == format!("setting:{}", setting.id))
                .unwrap_or_else(|| panic!("settings scope must answer {}", setting.id));
            assert_eq!(item.title, setting.title);
            assert_eq!(item.subtitle, setting.subtitle);
            assert_eq!(item.action_value, "settings");
            assert!(
                matches!(
                    serde_json::from_str::<ActionReference>(&item.action_argument),
                    Ok(ActionReference::Settings { uri }) if uri == setting.uri
                ),
                "settings URI mismatch for {}",
                setting.id
            );
        }
    }

    #[test]
    fn dispatch_maps_every_layout_without_touching_the_system() {
        let expected = [
            ("left", host::WindowAction::SnapLeft),
            ("right", host::WindowAction::SnapRight),
            ("top_left", host::WindowAction::SnapTopLeft),
            ("top_right", host::WindowAction::SnapTopRight),
            ("maximize", host::WindowAction::Maximize),
            ("minimize", host::WindowAction::Minimize),
            ("restore", host::WindowAction::Restore),
            ("center", host::WindowAction::Center),
        ];
        let host = MockHost::default();

        for (name, _) in expected {
            let result = dispatch(
                "layout",
                ActionReference::Layout {
                    action: name.to_owned(),
                },
                &host,
            );
            assert!(result.is_ok(), "layout {name} should be accepted");
        }

        let calls = host.calls();
        assert_eq!(calls.len(), expected.len());
        for (call, (_, action)) in calls.iter().zip(expected) {
            assert_eq!(
                call,
                &HostCall::ControlWindow {
                    hwnd: 0,
                    expected_title: String::new(),
                    action,
                }
            );
        }
    }

    #[test]
    fn dispatch_preserves_window_process_and_settings_guards() {
        let host = MockHost::default();

        dispatch(
            "focus",
            ActionReference::Focus {
                hwnd: 99,
                title: "Editor".to_owned(),
            },
            &host,
        )
        .unwrap();
        dispatch(
            "terminate",
            ActionReference::Terminate {
                pid: 42,
                name: "demo.exe".to_owned(),
            },
            &host,
        )
        .unwrap();
        dispatch(
            "settings",
            ActionReference::Settings {
                uri: "ms-settings:display".to_owned(),
            },
            &host,
        )
        .unwrap();

        assert_eq!(
            host.calls(),
            vec![
                HostCall::ControlWindow {
                    hwnd: 99,
                    expected_title: "Editor".to_owned(),
                    action: host::WindowAction::Focus,
                },
                HostCall::TerminateProcess {
                    pid: 42,
                    expected_name: "demo.exe".to_owned(),
                },
                HostCall::SystemAction {
                    action: host::SystemAction::Settings,
                    parameter: Some("ms-settings:display".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn dispatch_maps_every_power_action() {
        let expected = [
            ("lock", host::SystemAction::Lock),
            ("recycle_bin", host::SystemAction::RecycleBin),
            ("empty_recycle_bin", host::SystemAction::EmptyRecycleBin),
            ("sleep", host::SystemAction::Sleep),
            ("restart", host::SystemAction::Restart),
            ("shutdown", host::SystemAction::Shutdown),
            ("logoff", host::SystemAction::LogOff),
        ];
        let host = MockHost::default();

        for (name, _) in expected {
            dispatch(
                "system",
                ActionReference::System {
                    action: name.to_owned(),
                },
                &host,
            )
            .unwrap();
        }

        let calls = host.calls();
        assert_eq!(calls.len(), expected.len());
        for (call, (_, action)) in calls.iter().zip(expected) {
            assert_eq!(
                call,
                &HostCall::SystemAction {
                    action,
                    parameter: None,
                }
            );
        }
    }

    #[test]
    fn dispatch_rejects_mismatched_or_unknown_commands_without_host_calls() {
        let host = MockHost::default();

        assert!(
            dispatch(
                "focus",
                ActionReference::Layout {
                    action: "left".to_owned(),
                },
                &host,
            )
            .is_err()
        );
        assert!(
            dispatch(
                "layout",
                ActionReference::Layout {
                    action: "diagonal".to_owned(),
                },
                &host,
            )
            .is_err()
        );
        assert!(
            dispatch(
                "system",
                ActionReference::System {
                    action: "format_disk".to_owned(),
                },
                &host,
            )
            .is_err()
        );
        assert!(host.calls().is_empty());
    }
}
