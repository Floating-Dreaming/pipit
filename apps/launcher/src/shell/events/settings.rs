//! Settings, appearance, scope configuration, quick-link, and history events.
use super::prelude::*;
pub(crate) fn on_settings_requested(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    if let Some(view) = weak_view.upgrade() {
        open_settings_window(&view, state);
    }
}

pub(crate) fn on_settings_toggle_suggestion(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        let mut changed = true;
        {
            let mut state_ref = state.borrow_mut();
            match key.as_str() {
                "installed_apps" => state_ref.settings.suggestions.installed_apps = enabled,
                "builtin_tools" => state_ref.settings.suggestions.builtin_tools = enabled,
                "system_commands" => state_ref.settings.suggestions.system_commands = enabled,
                "folders" => state_ref.settings.suggestions.folders = enabled,
                "pipit_commands" => state_ref.settings.suggestions.pipit_commands = enabled,
                "recent_files" => state_ref.settings.suggestions.recent_files = enabled,
                "clipboard" => state_ref.settings.suggestions.clipboard = enabled,
                _ => changed = false,
            }
            if changed {
                save_settings_with_feedback(&view, &state_ref.settings, "建议设置已保存");
            }
        }
        if changed {
            refresh_current_view(&view, state);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn on_settings_set_suggestion_limit(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    limit: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.suggestions.limit = limit.clamp(
                settings::MIN_SUGGESTION_LIMIT,
                settings::MAX_SUGGESTION_LIMIT,
            );
            save_settings_with_feedback(&view, &state_ref.settings, "建议数量已更新");
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_set_result_limit(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    limit: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.results.limit =
                limit.clamp(settings::MIN_RESULT_LIMIT, settings::MAX_RESULT_LIMIT);
            save_settings_with_feedback(&view, &state_ref.settings, "搜索结果数量已更新");
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_set_section_limit(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    limit: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.results.section_limit =
                limit.clamp(settings::MIN_SECTION_LIMIT, settings::MAX_SECTION_LIMIT);
            save_settings_with_feedback(&view, &state_ref.settings, "分类预览数量已更新");
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

/// K2‴: the tab bar disappears below this hit threshold (default 10).
pub(crate) fn on_settings_set_scope_tabs_min_results(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    limit: usize,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.scope_tabs_min_results = limit.clamp(
                settings::MIN_SCOPE_TABS_MIN_RESULTS,
                settings::MAX_SCOPE_TABS_MIN_RESULTS,
            );
            save_settings_with_feedback(&view, &state_ref.settings, "标签条显示门槛已更新");
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_behavior(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        match key.as_str() {
            "single_click_open" => {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.single_click_open = enabled;
                view.set_single_click_open(enabled);
                save_settings_with_feedback(
                    &view,
                    &state_ref.settings,
                    if enabled {
                        "已开启单击直接打开"
                    } else {
                        "已改为单击选中、双击或回车打开"
                    },
                );
            }
            "hide_on_focus_lost" => {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.hide_on_focus_lost = enabled;
                view.set_hide_on_focus_lost(enabled);
                save_settings_with_feedback(&view, &state_ref.settings, "失焦行为已保存");
            }
            "preserve_session" => {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.preserve_session = enabled;
                view.set_preserve_session(enabled);
                save_settings_with_feedback(
                    &view,
                    &state_ref.settings,
                    if enabled {
                        "已开启隐藏后记忆输入与当前页面"
                    } else {
                        "已改为重新唤起时清空输入与页面"
                    },
                );
            }
            "search_history" => {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.search_history_enabled = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启搜索历史记录"
                        } else {
                            "已暂停记录并隐藏搜索历史"
                        },
                    );
                }
                refresh_current_view(&view, state);
            }
            _ => {}
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_set_display_mode(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    mode: String,
) {
    if let Some(view) = weak_view.upgrade()
        && let Some(parsed) = DisplayMode::parse(&mode)
    {
        let mut state_ref = state.borrow_mut();
        state_ref.settings.display_mode = parsed;
        view.set_compact_mode(parsed == DisplayMode::Compact);
        save_settings_with_feedback(
            &view,
            &state_ref.settings,
            if parsed == DisplayMode::Compact {
                "已切换为单搜索框紧凑模式"
            } else {
                "已切换为搜索框+列表模式"
            },
        );
        drop(state_ref);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_set_color_mode(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    mode: String,
) {
    if let Some(view) = weak_view.upgrade()
        && let Some(parsed) = ColorMode::parse(&mode)
    {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.color_mode = parsed;
            save_settings_with_feedback(&view, &state_ref.settings, "配色模式已更新");
        }
        apply_current_theme(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_liquid_glass(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.liquid_glass = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启 iOS 26 液态玻璃效果"
                } else {
                    "已关闭液态玻璃效果"
                },
            );
        }
        apply_current_theme(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_frosted(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.frosted = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启磨砂质感层"
                } else {
                    "已关闭磨砂质感层"
                },
            );
        }
        apply_current_theme(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_shadow(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.shadow = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启面板投影"
                } else {
                    "已关闭面板投影"
                },
            );
        }
        apply_current_theme(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_auto_start(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        match pipit_platform_windows::set_auto_start_enabled(enabled) {
            Ok(()) => view.set_settings_feedback(
                if enabled {
                    "已开启开机自动启动"
                } else {
                    "已关闭开机自动启动"
                },
                false,
            ),
            Err(error) => view.set_settings_feedback(&error, true),
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_tray_item(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        let tray_items = {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.tray_item_overrides.insert(id, enabled);
            save_settings_with_feedback(&view, &state_ref.settings, "托盘快捷入口已更新");
            tray_menu::build_tray_quick_items(&state_ref.settings, &state_ref.installed_plugins)
        };
        view.set_tray_quick_items(&tray_items);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_select_theme(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    theme_id: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let reenable_plugin = state
            .borrow()
            .installed_plugins
            .iter()
            .any(|p| p.package.id == theme_id && !p.enabled);
        if reenable_plugin {
            let _ = plugin_packages::set_plugin_enabled(&theme_id, true);
            reload_installed_plugins(&view, state);
        }
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.active_theme = theme_id;
            save_settings_with_feedback(&view, &state_ref.settings, "主题已切换");
        }
        apply_current_theme(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_set_launch_behavior(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    target: String,
    behavior: String,
) {
    if let Some(view) = weak_view.upgrade()
        && let Some(parsed) = LaunchBehavior::parse(&behavior)
    {
        let mut state_ref = state.borrow_mut();
        match target.as_str() {
            "wechat" => state_ref.settings.wechat_launch_behavior = parsed,
            "qq" => state_ref.settings.qq_launch_behavior = parsed,
            "default" => state_ref.settings.default_launch_behavior = parsed,
            _ => return,
        }
        save_settings_with_feedback(
            &view,
            &state_ref.settings,
            if parsed == LaunchBehavior::FocusExisting {
                "已设为优先切换已有窗口"
            } else {
                "已设为重新打开应用"
            },
        );
        drop(state_ref);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_web_engine(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        let mut changed = true;
        {
            let mut state_ref = state.borrow_mut();
            match key.as_str() {
                "show_in_results" => state_ref.settings.web_search.show_in_results = enabled,
                "edge_bing" => state_ref.settings.web_search.edge_bing = enabled,
                "google" => state_ref.settings.web_search.google = enabled,
                "baidu" => state_ref.settings.web_search.baidu = enabled,
                "github" => state_ref.settings.web_search.github = enabled,
                "wiki" => state_ref.settings.web_search.wiki = enabled,
                _ => changed = false,
            }
            if changed {
                save_settings_with_feedback(&view, &state_ref.settings, "网页搜索设置已保存");
            }
        }
        if changed {
            refresh_current_view(&view, state);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn on_settings_perf_refresh(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    if let Some(view) = weak_view.upgrade() {
        push_perf_snapshot(&view, state);
    }
}

pub(crate) fn on_settings_perf_reset(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    if let Some(view) = weak_view.upgrade() {
        state.borrow_mut().perf.reset_stats();
        push_perf_snapshot(&view, state);
        view.set_settings_feedback("监控统计已重置", false);
    }
}

pub(crate) fn on_settings_perf_release_idle_caches(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade() {
        release_idle_caches(&view, state);
        push_perf_snapshot(&view, state);
        view.set_settings_feedback("已释放窗口/进程快照、历史图标与临时结果缓存", false);
    }
}

pub(crate) fn on_settings_add_folder(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    path: String,
) {
    if let Some(view) = weak_view.upgrade() {
        match file_index::add_custom_folder(&path) {
            Ok(_) => {
                view.clear_settings_inputs(true, false, false);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                start_file_index_refresh(&view);
                view.set_settings_feedback("目录已添加并正在刷新索引", false);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_remove_folder(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    path: String,
) {
    if let Some(view) = weak_view.upgrade() {
        match file_index::remove_custom_folder(&path) {
            Ok(_) => {
                view.update_settings(build_settings_snapshot(&state.borrow()));
                start_file_index_refresh(&view);
                view.set_settings_feedback("目录已移除并正在刷新索引", false);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_refresh_file_index(weak_view: &LauncherHandle) {
    if let Some(view) = weak_view.upgrade() {
        start_file_index_refresh(&view);
        view.set_settings_feedback("正在后台刷新文件索引…", false);
    }
}

pub(crate) fn on_settings_toggle_scope_pinned(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    pinned: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.pinned_scopes.insert(id, pinned);
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if pinned {
                    "已在搜索分类栏显示"
                } else {
                    "已从搜索分类栏隐藏"
                },
            );
        }
        let _ = rebuild_scopes_and_hotkeys(state, false);
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_default_search_source(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: String,
    enabled: bool,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let label = settings::default_search_source_spec(&key)
        .map_or(key.clone(), |spec| spec.label.to_owned());
    let updated = {
        let mut state_ref = state.borrow_mut();
        let updated = state_ref.settings.set_default_search_source(&key, enabled);
        if updated {
            state_ref.full_results_query.clear();
            state_ref.full_results_scope.clear();
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                &if enabled {
                    format!("「{label}」已加入默认搜索")
                } else {
                    format!("「{label}」已改为仅在对应 Tab 搜索")
                },
            );
        }
        updated
    };
    if !updated {
        return;
    }
    refresh_current_view(&view, state);
    if enabled && key == settings::DEFAULT_SEARCH_SOURCE_APPS {
        schedule_app_refresh_if_needed(&view, state);
    }
    schedule_scope_source_refreshes(&view, state, true);
    schedule_content_scan_for_query(&view, state);
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

pub(crate) fn on_settings_toggle_hide_empty_tabs(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.hide_empty_tabs = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启自动隐藏无结果分类 Tab"
                } else {
                    "已显示所有已启用分类 Tab"
                },
            );
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_source_hints(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.source_hints = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启「在其他来源」提示"
                } else {
                    "已关闭「在其他来源」提示"
                },
            );
        }
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_toggle_update_auto_check(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        {
            let mut state_ref = state.borrow_mut();
            state_ref.settings.update_auto_check = enabled;
            save_settings_with_feedback(
                &view,
                &state_ref.settings,
                if enabled {
                    "已开启启动时自动检查更新"
                } else {
                    "已关闭启动时自动检查更新"
                },
            );
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn on_settings_move_scope(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    delta: i32,
) {
    if let Some(view) = weak_view.upgrade() {
        let moved = {
            let mut state_ref = state.borrow_mut();
            let mut order: Vec<String> = state_ref
                .scope_registry
                .configurable_primary_scopes()
                .into_iter()
                .map(|s| s.id.clone())
                .collect();
            if let Some(pos) = order.iter().position(|existing| existing == &id) {
                let target = pos as isize + delta as isize;
                if target >= 0 && (target as usize) < order.len() {
                    order.swap(pos, target as usize);
                    state_ref.settings.scope_order = order;
                    save_settings_with_feedback(&view, &state_ref.settings, "已更新分类 Tab 顺序");
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if moved {
            let _ = rebuild_scopes_and_hotkeys(state, false);
            refresh_current_view(&view, state);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn on_settings_move_match_priority(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    delta: i32,
) {
    if let Some(view) = weak_view.upgrade() {
        let moved = {
            let mut state_ref = state.borrow_mut();
            let priority = &mut state_ref.settings.match_priority;
            let Some(position) = priority
                .iter()
                .position(|rule| rule.as_str().eq_ignore_ascii_case(&id))
            else {
                return;
            };
            let target = position as isize + delta as isize;
            if target < 0 || target as usize >= priority.len() || delta == 0 {
                false
            } else {
                priority.swap(position, target as usize);
                save_settings_with_feedback(&view, &state_ref.settings, "匹配优先级已调整");
                true
            }
        };
        if moved {
            refresh_current_view(&view, state);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn on_settings_add_quick_link(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    keyword: String,
    title: String,
    url_template: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let link = QuickLink {
            keyword: keyword.trim().to_owned(),
            title: if title.trim().is_empty() {
                keyword.trim().to_owned()
            } else {
                title.trim().to_owned()
            },
            url_template: url_template.trim().to_owned(),
        };
        let result = {
            let mut state_ref = state.borrow_mut();
            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                catalog.save_quicklink(link)
            } else {
                Ok(())
            }
        };
        match result {
            Ok(()) => {
                view.clear_settings_inputs(false, true, false);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                view.set_settings_feedback("快捷链接已保存", false);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_remove_quick_link(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    keyword: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let result = {
            let mut state_ref = state.borrow_mut();
            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                catalog.delete_quicklink(&keyword)
            } else {
                Ok(false)
            }
        };
        match result {
            Ok(true) => {
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                view.set_settings_feedback("快捷链接已删除", false);
            }
            Ok(false) => view.set_settings_feedback("未找到该快捷链接", true),
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_clear_search_history(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade()
        && pipit_platform_windows::confirm("Pipit", "确定清空所有已保存的搜索历史吗？")
    {
        state.borrow_mut().search_history.clear();
        refresh_current_view(&view, state);
        view.update_settings(build_settings_snapshot(&state.borrow()));
        view.set_settings_feedback("搜索历史已清空", false);
    }
}

pub(crate) fn on_settings_reset_frecency(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade()
        && pipit_platform_windows::confirm(
            "Pipit",
            "确定重置使用频率排序学习数据吗？（不会删除搜索历史）",
        )
    {
        state.borrow_mut().frecency.clear();
        refresh_current_view(&view, state);
        view.set_settings_feedback("已重置排序学习数据", false);
    }
}

pub(crate) fn on_settings_open_about(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    if let Some(view) = weak_view.upgrade() {
        // Refresh the update state and version fields before the About page
        // becomes visible so a background check result is never stale.
        view.update_settings(build_settings_snapshot(&state.borrow()));
        if let Err(error) = view.show_about() {
            view.set_settings_feedback(&format!("无法打开关于窗口：{error}"), true);
        }
    }
}
