//! Unit tests for `kernel::actions`.

use super::*;
use crate::commands::Action;
use crate::context_actions::CONTEXT_ACTION_STALE_MESSAGE;
use crate::context_actions::{
    ContextActionChoice, ContextActionSnapshot, HostContextKind, HostContextTarget,
};
use crate::kernel::navigation::dynamic_result_id;
use crate::kernel::test_support::*;
use crate::plugin_packages::{
    ContextActionPlatform, ContextActionTargetKind, PluginContextActionSpec, PluginPermissions,
};
use pipit_protocol::view::UiAction;

#[test]
fn action_panel_places_view_detail_before_dynamic_secondary_actions() {
    let mut res = result(Action::CopyText("Hello".into()), "你好");
    res.item.id = dynamic_result_id(0);
    res.plugin_id = Some("com.pipit.translate".into());
    res.secondary_actions = vec![
        (
            "译为中文".into(),
            Action::DynamicEnterScope {
                plugin_id: "com.pipit.translate".into(),
                scope_id: "to-zh".into(),
            },
        ),
        (
            "重试".into(),
            Action::DynamicRetryQuery {
                plugin_id: "com.pipit.translate".into(),
            },
        ),
    ];
    let host = host_action_options_for(&res);
    let panel = action_options_for_panel(&res, &[], true);
    assert_eq!(panel.len(), host.len() + 1 + 2);
    assert_eq!(panel[host.len()].ui.title, "查看详情");
    assert!(matches!(
        &panel[host.len()].kind,
        ActionKind::Primary(Action::OpenDynamicDetail { plugin_id, result_key })
            if plugin_id == "com.pipit.translate" && *result_key == res.item.id
    ));
    assert_eq!(panel[host.len() + 1].ui.title, "译为中文");
    assert_eq!(panel[host.len() + 2].ui.title, "重试");

    let without_detail = action_options_for_panel(&res, &[], false);
    assert_eq!(without_detail.len(), host.len() + 2);
    assert!(
        without_detail
            .iter()
            .all(|option| option.ui.title != "查看详情")
    );
}

#[test]
fn window_actions_offer_topmost_and_unpin_layouts() {
    let options = host_action_options_for(&result(Action::FocusWindow(42), "Demo Window"));
    let titles: Vec<&str> = options.iter().map(|o| o.ui.title.as_str()).collect();
    let pin = options
        .iter()
        .find(|option| option.ui.title == "窗口置顶")
        .unwrap_or_else(|| panic!("missing 窗口置顶 option: {titles:?}"));
    assert!(matches!(
        &pin.kind,
        ActionKind::Primary(Action::Layout(42, crate::commands::WindowLayout::Topmost))
    ));
    let unpin = options
        .iter()
        .find(|option| option.ui.title == "取消置顶")
        .unwrap_or_else(|| panic!("missing 取消置顶 option: {titles:?}"));
    assert!(matches!(
        &unpin.kind,
        ActionKind::Primary(Action::Layout(
            42,
            crate::commands::WindowLayout::UnpinTopmost
        ))
    ));
}

#[test]
fn file_actions_offer_open_reveal_and_copy_path() {
    let options = action_options_for(&result(
        Action::OpenPath("C:\\docs\\report.pdf".into()),
        "report",
    ));
    let titles = options
        .iter()
        .map(|option| option.ui.title.as_str())
        .collect::<Vec<_>>();

    assert!(titles.contains(&"打开"));
    assert!(titles.contains(&if cfg!(target_os = "macos") {
        "在访达中显示"
    } else {
        "在资源管理器中显示"
    }));
    assert!(titles.contains(&"复制路径"));
    assert!(matches!(options[0].kind, ActionKind::Primary(_)));
}

fn context_choice(
    plugin_id: &str,
    plugin_name: &str,
    action_id: &str,
    label: &str,
    priority: u8,
    result_key: u64,
) -> ContextActionChoice {
    let target = HostContextTarget {
        result_key,
        path: std::env::temp_dir()
            .join("pipit-panel-context-target")
            .to_string_lossy()
            .into_owned(),
        kind: HostContextKind::Folder,
        source: "host.files".to_owned(),
    };
    ContextActionChoice {
        snapshot: ContextActionSnapshot {
            result_key,
            target,
            plugin_id: plugin_id.to_owned(),
            plugin_name: plugin_name.to_owned(),
            plugin_version: "1.0.0".to_owned(),
            plugin_permissions: PluginPermissions::default(),
            action: PluginContextActionSpec {
                id: action_id.to_owned(),
                label: label.to_owned(),
                command: "open".to_owned(),
                targets: vec![ContextActionTargetKind::Folder],
                platforms: vec![ContextActionPlatform::Windows],
                priority,
            },
            command: "open".to_owned(),
        },
        icon_kind: "plugin".to_owned(),
        icon_text: plugin_name
            .chars()
            .next()
            .map(|character| character.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "P".to_owned()),
        accent: 2,
    }
}

fn synthetic_action_options(count: usize) -> Vec<crate::kernel::state::ActionOption> {
    (0..count)
        .map(|index| crate::kernel::state::ActionOption {
            ui: UiAction {
                title: format!("动作 {index}"),
                subtitle: String::new(),
                icon_text: "T".to_owned(),
                icon_kind: "plugin".to_owned(),
                accent: 0,
            },
            kind: ActionKind::Primary(Action::CopyText(format!("value-{index}"))),
        })
        .collect()
}

#[test]
fn action_panel_orders_host_context_and_secondary_actions() {
    let mut file = result(
        Action::OpenPath(std::path::PathBuf::from(r"C:\docs\report.pdf")),
        "report.pdf",
    );
    file.item.group = "文件".into();
    file.secondary_actions = vec![("Secondary Action".into(), Action::CopyText("s".into()))];
    let choices = vec![
        context_choice(
            "com.example.ide",
            "IDE Plugin",
            "open_vscode",
            "Open in VS Code",
            99,
            1,
        ),
        context_choice(
            "com.example.ide",
            "IDE Plugin",
            "open_idea",
            "Open in IDEA",
            1,
            1,
        ),
    ];
    let panel = action_options_for_panel(&file, &choices, false);
    let host = host_action_options_for(&file);
    assert!(host.len() >= 4);
    assert_eq!(panel.len(), host.len() + choices.len() + 1);
    assert_eq!(panel[0].ui.title, "打开");
    assert!(panel[..host.len()].iter().all(|option| !matches!(
        option.kind,
        ActionKind::Context(_) | ActionKind::PageNext | ActionKind::PageBack
    )));
    for (offset, choice) in choices.iter().enumerate() {
        let option = &panel[host.len() + offset];
        assert_eq!(option.ui.title, choice.snapshot.action.label);
        assert_eq!(option.ui.subtitle, "IDE Plugin");
        assert_eq!(option.ui.icon_kind, "plugin");
        assert_eq!(option.ui.icon_text, "I");
        assert_eq!(option.ui.accent, 2);
        assert!(
            matches!(&option.kind, ActionKind::Context(snapshot) if snapshot.as_ref() == &choice.snapshot)
        );
    }
    let secondary = panel.last().unwrap();
    assert_eq!(secondary.ui.title, "Secondary Action");
    assert!(matches!(
        secondary.kind,
        ActionKind::Primary(Action::CopyText(_))
    ));

    let built = context_action_option(&choices[0]);
    assert_eq!(built.ui.title, "Open in VS Code");
    assert_eq!(built.ui.subtitle, "IDE Plugin");
    assert_eq!(built.ui.icon_kind, "plugin");
    assert_eq!(built.ui.icon_text, "I");
    assert_eq!(built.ui.accent, 2);
}

#[test]
fn action_panel_pagination_is_bounded_and_labels_more_and_back() {
    for total in [0usize, 1, 7, 8, 9] {
        let all = synthetic_action_options(total);
        let (page, plan) = paginated_action_options(&all, 0);
        assert_eq!(page.len(), total);
        assert_eq!((plan.page, plan.total_pages), (0, 1));
        assert!(
            page.iter()
                .all(|option| matches!(option.kind, ActionKind::Primary(Action::CopyText(_))))
        );
        for (index, option) in page.iter().enumerate() {
            assert_eq!(option.ui.title, format!("动作 {index}"));
        }
    }

    let all = synthetic_action_options(24);
    let mut actual_titles = Vec::new();
    for page_index in 0..3 {
        let (page, plan) = paginated_action_options(&all, page_index);
        assert_eq!(plan.page, page_index);
        let actual: Vec<_> = page
            .iter()
            .filter(|option| matches!(option.kind, ActionKind::Primary(_)))
            .collect();
        assert_eq!(actual.len(), 8);
        actual_titles.extend(actual.iter().map(|option| option.ui.title.clone()));
        match page_index {
            0 => {
                assert_eq!(page.len(), 9);
                assert_eq!(page[8].ui.title, "更多操作（16）…");
                assert!(matches!(page[8].kind, ActionKind::PageNext));
                assert!(page.iter().all(|option| option.ui.title != "返回"));
            }
            1 => {
                assert_eq!(page.len(), 10);
                assert_eq!(page[8].ui.title, "更多操作（8）…");
                assert!(matches!(page[8].kind, ActionKind::PageNext));
                assert_eq!(page[9].ui.title, "返回");
                assert!(matches!(page[9].kind, ActionKind::PageBack));
            }
            _ => {
                assert_eq!(page.len(), 9);
                assert_eq!(page[8].ui.title, "返回");
                assert!(matches!(page[8].kind, ActionKind::PageBack));
                assert!(
                    page.iter()
                        .all(|option| !matches!(option.kind, ActionKind::PageNext))
                );
            }
        }
    }
    assert_eq!(actual_titles.len(), 24);
    for (index, title) in actual_titles.iter().enumerate() {
        assert_eq!(title, &format!("动作 {index}"));
    }
    let (page, plan) = paginated_action_options(&all, 99);
    assert_eq!(plan.page, 2);
    assert_eq!(page[8].ui.title, "返回");
}

#[test]
fn host_actions_stay_first_and_all_layers_remain_reachable() {
    let mut file = result(
        Action::OpenPath(std::path::PathBuf::from(r"C:\docs\report.pdf")),
        "report.pdf",
    );
    file.item.group = "文件".into();
    file.secondary_actions = vec![
        ("Secondary A".into(), Action::CopyText("a".into())),
        ("Secondary B".into(), Action::CopyText("b".into())),
    ];
    let choices: Vec<_> = (0..24)
        .map(|index| {
            context_choice(
                "com.example.ide",
                "IDE Plugin",
                &format!("action_{index:02}"),
                &format!("Context Action {index}"),
                50,
                1,
            )
        })
        .collect();
    let host_titles: Vec<_> = host_action_options_for(&file)
        .into_iter()
        .map(|option| option.ui.title)
        .collect();
    let all = action_options_for_panel(&file, &choices, false);
    assert!(all.len() > 24);
    assert_eq!(all.len(), host_titles.len() + 24 + 2);

    let mut reachable = Vec::new();
    let total_pages = crate::context_actions::action_page_plan(all.len(), 0).total_pages;
    assert!(total_pages >= 4);
    for page_index in 0..total_pages {
        let (page, _) = paginated_action_options(&all, page_index);
        for option in page {
            if matches!(option.kind, ActionKind::PageNext | ActionKind::PageBack) {
                continue;
            }
            reachable.push(option.ui.title.clone());
        }
    }
    assert_eq!(reachable.len(), all.len());
    assert_eq!(&reachable[..host_titles.len()], host_titles.as_slice());
    for (index, choice) in choices.iter().enumerate() {
        assert_eq!(
            reachable[host_titles.len() + index],
            choice.snapshot.action.label
        );
    }
    assert_eq!(
        &reachable[host_titles.len() + 24..],
        ["Secondary A", "Secondary B"]
    );
    let unique: std::collections::HashSet<_> = reachable.iter().cloned().collect();
    assert_eq!(unique.len(), reachable.len());
}

#[test]
fn context_action_stale_message_is_stable() {
    assert_eq!(CONTEXT_ACTION_STALE_MESSAGE, "目标或插件已变化，请重试");
}

#[test]
fn row_selection_change_clears_host_panel_and_only_closes_existing_overlay() {
    let mut selected_key = Some(7);
    let mut action_options = synthetic_action_options(3);
    let mut action_panel = Some(crate::kernel::state::ActionPanelState {
        result_key: 7,
        target: None,
        all_options: synthetic_action_options(2),
        page: 0,
    });
    assert!(select_result_key(
        &mut selected_key,
        &mut action_options,
        &mut action_panel,
        42,
    ));
    assert_eq!(selected_key, Some(42));
    assert!(action_options.is_empty());
    assert!(action_panel.is_none());
    assert!(should_close_action_overlay(true, true));
    assert!(!should_close_action_overlay(false, true));
    assert!(!should_close_action_overlay(true, false));

    assert!(!select_result_key(
        &mut selected_key,
        &mut action_options,
        &mut action_panel,
        43,
    ));
    assert_eq!(selected_key, Some(43));
    assert!(action_options.is_empty());
    assert!(action_panel.is_none());
}
