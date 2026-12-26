//! Query, navigation, action-panel, and search-result events.
use super::prelude::*;
pub(crate) fn on_query_edited(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    text: String,
    at: Instant,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let state_owner = Rc::clone(state);
    let mut state = state.borrow_mut();
    invalidate_action_panel(Some(&view), &mut state);
    let pending_injection_at = state
        .benchmark
        .as_mut()
        .and_then(|progress| progress.pending_injection_at.take());

    state.ime_sequence += 1;
    if let Some(log) = &state.ime_log {
        let sequence = state.ime_sequence;
        log.record(ImeCommitRecord {
            sequence,
            monotonic_micros: duration_micros(at.saturating_duration_since(state.started_at)),
            utf8_bytes: text.len(),
            char_count: text.chars().count(),
        });
    }

    state.query = text.clone();
    if let Some(prefix) = state
        .active_tool
        .as_ref()
        .map(|context| context.prefix.clone())
        && !text.starts_with(&prefix)
    {
        state.active_tool = None;
        view.set_active_tool("", "");
    }
    // Cancel any in-flight file content search whenever query changes.
    state.content_cancel.store(true, Ordering::Relaxed);
    let tool_active = state.active_tool.is_some();
    let explicit_content = if tool_active {
        None
    } else {
        content_search::parse_content_query(&text).map(str::to_owned)
    };
    let resolved = if tool_active {
        scopes::ResolvedQuery {
            scope_id: "all".to_owned(),
            effective_query: text.clone(),
            inline_triggered: false,
        }
    } else {
        state
            .scope_registry
            .parse_scoped_query(&text, &state.active_scope_id)
    };
    if !text.trim().is_empty() {
        schedule_volatile_refresh_if_needed(&view, &mut state);
    }
    let is_explicit_content = explicit_content.is_some();
    if is_explicit_content {
        // Leaving for the content-search view must drop any pending
        // dynamic debounce and snapshot so an old timer cannot fire a
        // stale dynamic query while the content view is showing.
        dynamic_query_fields(&mut state).reset_snapshot();
        stop_dynamic_query_timer(&state);
        let needle = explicit_content.unwrap_or_else(|| resolved.effective_query.clone());
        let next_gen = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        state.content_cancel = Arc::clone(&cancel_flag);
        state.content_hit_count = 0;
        state.content_hits.clear();
        if state.full_results_query != needle {
            let (_, base_results) = search_backend_with_home(
                &state.backend,
                &state.frecency,
                &state.search_history,
                &state.settings,
                &needle,
                false,
            );
            state.full_results = base_results;
            state.full_results_query = needle.clone();
        }
        let placeholder = content_search_placeholder(&needle);
        let rows = vec![placeholder.item.clone()];
        let selected_key = Some(placeholder.item.id);
        state.selected_key = selected_key;
        state.current_results = vec![placeholder];
        state.more_scopes.clear();
        state.source_hints.clear();
        let count_overrides = scope_count_overrides(&state, &needle, None);
        let primary_chips = state.scope_registry.primary_chips_with_overrides(
            &state.full_results,
            "files:content",
            &count_overrides,
            state.settings.hide_empty_tabs,
        );
        state.visible_primary_scope_ids = primary_chips.iter().map(|c| c.key.clone()).collect();
        let sub_chips = state.scope_registry.sub_scope_chips_with_overrides(
            &state.full_results,
            "files:content",
            &count_overrides,
            state.settings.hide_empty_tabs,
        );
        state.visible_sub_scope_ids = sub_chips.iter().map(|c| c.key.clone()).collect();
        let scope_placeholder = state
            .scope_registry
            .get("files:content")
            .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
            .to_owned();
        let active_label = state.scope_registry.display_label("files:content");
        let too_short = needle.chars().count() < 2;
        let files_handle = view.files_handle();
        if !too_short && state.settings.plugins.files {
            spawn_content_search_worker(files_handle, next_gen, cancel_flag, needle);
        }
        view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
        view.set_rows(rows, selected_key);
        view.set_status(if too_short {
            "文件内容搜索 · 请至少输入 2 个字符"
        } else {
            "文件内容搜索 · 正在后台检索文本与代码…"
        });
        view.request_redraw();
        return;
    }
    let query_started = Instant::now();
    let show_home = text.trim().is_empty() && state.active_scope_id == "all";
    let (rows, current_results, primary_chips, sub_chips, active_label, scope_placeholder) =
        compute_scoped_view(
            &mut state,
            &text,
            &resolved,
            show_home,
            false,
            DynamicQueryMode::Debounced,
        );
    stop_stale_dynamic_query_timer(&state);
    arm_dynamic_query_debounce(&mut state, &state_owner);
    let matched_rows = rows.iter().filter(|row| !row.is_header).count();
    // Always default selection to the first selectable item when query changes so Enter opens it directly.
    let selected_key = default_selection_for_rows(&rows, &state.source_hints);
    state.selected_key = selected_key;
    state.current_results = current_results;
    if scope_needs_content_scan(&resolved.scope_id)
        && state.settings.plugins.files
        && resolved.effective_query.chars().count() >= 2
    {
        let next_gen = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        state.content_cancel = Arc::clone(&cancel_flag);
        state.content_hit_count = 0;
        state.content_hits.clear();
        spawn_content_search_worker(
            view.files_handle(),
            next_gen,
            cancel_flag,
            resolved.effective_query.clone(),
        );
    }
    state
        .perf
        .record_query(duration_micros(query_started.elapsed()));

    view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
    view.set_rows(rows, selected_key);
    let status = status_for_state(&state);
    view.set_status(&status);
    let model_committed_at = Instant::now();
    view.request_redraw();
    let redraw_requested_at = Instant::now();

    let recorder = state.recorder.as_ref().cloned();
    if let (Some(injection_at), Some(progress), Some(recorder)) =
        (pending_injection_at, state.benchmark.as_mut(), recorder)
    {
        progress.completed_samples += 1;
        let sequence = progress.completed_samples;
        recorder.borrow_mut().record_query(
            sequence,
            QueryTiming {
                injection_to_callback_us: duration_micros(
                    at.saturating_duration_since(injection_at),
                ),
                callback_to_model_commit_us: duration_micros(
                    model_committed_at.saturating_duration_since(at),
                ),
                injection_to_model_commit_us: duration_micros(
                    model_committed_at.saturating_duration_since(injection_at),
                ),
                injection_to_redraw_requested_us: duration_micros(
                    redraw_requested_at.saturating_duration_since(injection_at),
                ),
                matched_rows,
            },
        );
    }
}

pub(crate) fn on_row_selected(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>, key: u64) {
    let had_panel = {
        let mut state_ref = state.borrow_mut();
        select_result_in_state(&mut state_ref, key)
    };
    if had_panel
        && let Some(view) = weak_view.upgrade()
        && view.is_actions_open()
    {
        view.close_actions();
    }
}

pub(crate) fn on_row_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: u64,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    activate_row(&view, state, key);
}

pub(crate) fn on_row_clicked(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>, key: u64) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let target = {
        let state_ref = state.borrow();
        row_clicked_target(
            key,
            &state_ref.source_hints,
            &state_ref.more_scopes,
            &state_ref.current_results,
            state_ref
                .dynamic_plugin_owner
                .as_ref()
                .map(|plugin| plugin.package.id.as_str()),
            &state_ref.dynamic_plugin_items,
        )
    };
    if target == RowClickedTarget::DynamicDetail {
        {
            let mut state_ref = state.borrow_mut();
            invalidate_action_panel(Some(&view), &mut state_ref);
        }
        let plugin_id = {
            let state_ref = state.borrow();
            state_ref
                .current_results
                .iter()
                .find(|result| result.item.id == key)
                .and_then(|result| result.plugin_id.clone())
                .unwrap_or_default()
        };
        open_dynamic_detail(&view, state, &plugin_id, key);
        return;
    }
    activate_row(&view, state, key);
}

pub(crate) fn on_scope_selected(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    scope_key: String,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    select_scope(&view, state, &scope_key);
}

pub(crate) fn on_cycle_scope(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    delta: i32,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    cycle_visible_scope(&view, state, false, delta);
}

pub(crate) fn on_cycle_primary_scope(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    delta: i32,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    cycle_visible_scope(&view, state, true, delta);
}

pub(crate) fn on_tool_token_dismissed(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if dismiss_active_tool(&view, state) {
        refresh_current_view(&view, state);
        view.set_status("已退出当前工具 · 可继续搜索");
        view.request_redraw();
    }
}

pub(crate) fn on_escape_pressed(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if dismiss_active_tool(&view, state) {
        refresh_current_view(&view, state);
        view.set_status("已退出当前工具 · 可继续搜索");
        view.request_redraw();
        return;
    }
    let reset_scope = {
        let mut state_ref = state.borrow_mut();
        if state_ref.active_scope_id != "all" {
            state_ref.active_scope_id = "all".to_owned();
            state_ref.content_cancel.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    };
    if reset_scope {
        refresh_current_view(&view, state);
    } else {
        let _ = view.hide();
        #[cfg(windows)]
        {
            let hwnd = pipit_platform_windows::last_foreground_window();
            if hwnd != 0 && !pipit_platform_windows::foreground_is_lock_screen() {
                pipit_platform_windows::activate_window(hwnd);
            }
        }
    }
}

pub(crate) fn on_row_secondary_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    key: u64,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let (target, had_panel) = {
        let mut state = state.borrow_mut();
        if state.source_hints.contains_key(&key) {
            return;
        }
        let target = secondary_activation_target(&state.current_results, &state.source_hints, key);
        let had_panel = select_result_in_state(&mut state, key);
        (target, had_panel)
    };
    if should_close_action_overlay(had_panel, view.is_actions_open()) {
        view.close_actions();
    }
    match target {
        SecondaryActivationTarget::Result(Some(action)) => {
            execute_secondary_action(action, &view, state, key);
        }
        SecondaryActivationTarget::Result(None) | SecondaryActivationTarget::SourceHint => {
            view.set_status("此结果没有辅助动作");
            view.request_redraw();
        }
    }
}

pub(crate) fn on_actions_requested(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let prepared = {
        let state_ref = state.borrow();
        state_ref.selected_key.and_then(|key| {
            let result = state_ref
                .current_results
                .iter()
                .find(|result| result.item.id == key)?;
            let (target, context_choices) = collect_context_choices_for_state(&state_ref, result);
            let has_detail = result_is_dynamic_detail(&state_ref, result);
            let all_options = action_options_for_panel(result, &context_choices, has_detail);
            let (page_options, plan) = paginated_action_options(&all_options, 0);
            Some((key, target, all_options, page_options, plan.page))
        })
    };
    let Some((key, target, all_options, page_options, page)) = prepared else {
        {
            let mut state_ref = state.borrow_mut();
            clear_action_panel(&mut state_ref);
        }
        view.set_status("当前条目没有可用操作");
        view.request_redraw();
        return;
    };
    if page_options.is_empty() {
        {
            let mut state_ref = state.borrow_mut();
            clear_action_panel(&mut state_ref);
        }
        view.set_status("当前条目没有可用操作");
        view.request_redraw();
        return;
    }
    let ui_actions = page_options
        .iter()
        .map(|option| option.ui.clone())
        .collect();
    {
        let mut state_ref = state.borrow_mut();
        state_ref.action_options = page_options;
        state_ref.action_panel = Some(ActionPanelState {
            result_key: key,
            target,
            all_options,
            page,
        });
    }
    if view.set_actions(ui_actions) {
        view.set_status("操作 · ↑↓ 选择 · Enter 执行 · Esc 返回");
        view.request_redraw();
    } else {
        let mut state_ref = state.borrow_mut();
        clear_action_panel(&mut state_ref);
    }
}

pub(crate) fn on_actions_dismissed(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    {
        let mut state_ref = state.borrow_mut();
        clear_action_panel(&mut state_ref);
    }
    let hint = status_for_state(&state.borrow());
    view.set_status(&hint);
    view.request_redraw();
}

pub(crate) fn on_action_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let option = { state.borrow().action_options.get(index).cloned() };
    let Some(option) = option else {
        return;
    };
    if matches!(&option.kind, ActionKind::PageNext | ActionKind::PageBack) {
        let delta = if matches!(&option.kind, ActionKind::PageNext) {
            1
        } else {
            -1
        };
        if apply_action_panel_page(&view, state, delta) {
            return;
        }
        {
            let mut state_ref = state.borrow_mut();
            clear_action_panel(&mut state_ref);
        }
        view.close_actions();
        view.set_status(CONTEXT_ACTION_STALE_MESSAGE);
        view.request_redraw();
        return;
    }
    if let ActionKind::Context(snapshot) = &option.kind {
        execute_context_action(snapshot, &view, state);
        return;
    }
    view.close_actions();
    {
        let mut state_ref = state.borrow_mut();
        clear_action_panel(&mut state_ref);
    }
    let (key, hint) = {
        let state_ref = state.borrow();
        (
            state_ref.selected_key.unwrap_or(0),
            status_for_state(&state_ref),
        )
    };
    view.set_status(&hint);
    match option.kind {
        ActionKind::Primary(action) => execute_action(action, &view, state, key),
        ActionKind::Secondary(action) => execute_secondary_action(action, &view, state, key),
        ActionKind::Context(_) | ActionKind::PageNext | ActionKind::PageBack => {}
    }
}

pub(crate) fn on_files_ready(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    files: Vec<FileHit>,
    finished: bool,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let (apps, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| file.is_app);
    {
        let mut state = state.borrow_mut();
        if finished {
            state.status_hint = match (&state.clipboard_watcher, state.clipboard_persist) {
                (Some(_), true) => "剪贴板历史已开启 · 加密保存".to_owned(),
                (Some(_), false) => "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned(),
                (None, _) => {
                    format!("{} 唤起 · Esc 隐藏", hotkey_label(state.settings.hotkey))
                }
            };
        }
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            if !apps.is_empty() {
                catalog.set_apps(
                    apps.into_iter()
                        .map(|app| AppEntry {
                            id: app.id,
                            name: app.name,
                            path: app.path.into(),
                            group: app.group,
                            icon: app.icon,
                        })
                        .collect(),
                );
            }
            if !files.is_empty() {
                catalog.set_files(
                    files
                        .into_iter()
                        .map(|file| FileEntry {
                            id: file.id,
                            name: file.name,
                            path: file.path.into(),
                            group: file.group,
                            is_directory: file.is_directory,
                            icon: file.icon,
                        })
                        .collect(),
                );
            }
        }
        if state.query.trim().is_empty() {
            state.selected_key = None;
        }
    }
    refresh_current_view(&view, state);
}

pub(crate) fn on_files_appended(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    files: Vec<FileHit>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let files = files
        .into_iter()
        .map(|file| FileEntry {
            id: file.id,
            name: file.name,
            path: file.path.into(),
            group: file.group,
            is_directory: file.is_directory,
            icon: file.icon,
        })
        .collect::<Vec<_>>();
    if let SearchBackend::Commands(catalog) = &mut state.borrow_mut().backend {
        catalog.append_files(files);
    }
    if view.is_visible() {
        refresh_current_view(&view, state);
    }
}

pub(crate) fn on_windows_ready(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    windows: Vec<WindowHit>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let entries = windows
        .into_iter()
        .map(|window| WindowEntry {
            hwnd: window.hwnd,
            title: window.title,
            process_name: window.process_name,
        })
        .collect::<Vec<_>>();
    let page_open = {
        let mut state = state.borrow_mut();
        state
            .volatile_refresh_in_flight
            .store(false, Ordering::Relaxed);
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_windows(entries);
        }
        if let Some(ActivePage::Windows {
            status: page_status,
            ..
        }) = &mut state.active_page
        {
            page_status.clear();
            true
        } else {
            false
        }
    };
    if view.is_visible() {
        if page_open {
            refresh_page_dynamic(&view, state);
        } else {
            refresh_current_view(&view, state);
        }
    }
}

pub(crate) fn on_processes_ready(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    processes: Vec<ProcessHit>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let entries = processes
        .into_iter()
        .map(|process| ProcessEntry {
            pid: process.pid,
            name: process.name,
        })
        .collect::<Vec<_>>();
    {
        let mut state = state.borrow_mut();
        state
            .volatile_refresh_in_flight
            .store(false, Ordering::Relaxed);
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_processes(entries);
        }
    }
    if view.is_visible() {
        refresh_current_view(&view, state);
    }
}

pub(crate) fn on_content_hits_ready(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    generation: u64,
    hits: Vec<ContentHit>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let current_gen = state.borrow().content_generation.load(Ordering::Relaxed);
    if generation != current_gen {
        return;
    }
    let (rows, selected_key, status, primary_chips, sub_chips, active_label, scope_placeholder) = {
        let mut state_ref = state.borrow_mut();
        let resolved = state_ref
            .scope_registry
            .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
        let explicit_content =
            content_search::parse_content_query(&state_ref.query).map(str::to_owned);
        let in_files_scope = scope_needs_content_scan(&resolved.scope_id);
        if explicit_content.is_none() && !in_files_scope {
            return;
        }
        let active_scope_id = if explicit_content.is_some() {
            "files:content"
        } else {
            resolved.scope_id.as_str()
        };
        let hit_count = hits.len();
        let content_results = hits
            .into_iter()
            .map(|hit| {
                let path_buf = PathBuf::from(&hit.path);
                SearchResult {
                    item: LauncherItem {
                        id: hit.id,
                        title: hit.name,
                        subtitle: format!("第 {} 行 · {}", hit.line_number, hit.snippet),
                        description: format!("{}（第 {} 行）", hit.path, hit.line_number),
                        group: "文件内容".to_owned(),
                        icon_text: "文".to_owned(),
                        icon_kind: "content".to_owned(),
                        accent: 2,
                        shortcut: "打开".to_owned(),
                        icon: None,
                        is_header: false,
                    },
                    action: Action::OpenPath(path_buf),
                    plugin_id: None,
                    telemetry_id: None,
                    secondary_actions: Vec::new(),
                }
            })
            .collect::<Vec<_>>();
        state_ref.content_hit_count = hit_count;
        invalidate_action_panel(Some(&view), &mut state_ref);
        state_ref.content_hits = content_results.clone();
        let needle = explicit_content
            .clone()
            .unwrap_or_else(|| resolved.effective_query.clone());
        let scoped_override = (active_scope_id == "files:content")
            .then_some(("files:content", content_results.len()));
        let count_overrides = scope_count_overrides(&state_ref, &needle, scoped_override);
        let primary_chips = state_ref.scope_registry.primary_chips_with_overrides(
            &state_ref.full_results,
            active_scope_id,
            &count_overrides,
            state_ref.settings.hide_empty_tabs,
        );
        state_ref.visible_primary_scope_ids = primary_chips.iter().map(|c| c.key.clone()).collect();
        let sub_chips = state_ref.scope_registry.sub_scope_chips_with_overrides(
            &state_ref.full_results,
            active_scope_id,
            &count_overrides,
            state_ref.settings.hide_empty_tabs,
        );
        state_ref.visible_sub_scope_ids = sub_chips.iter().map(|c| c.key.clone()).collect();
        let scope_placeholder = state_ref
            .scope_registry
            .get(active_scope_id)
            .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
            .to_owned();
        let active_label = if explicit_content.is_some() || active_scope_id != "all" {
            state_ref.scope_registry.display_label(active_scope_id)
        } else {
            String::new()
        };
        if explicit_content.is_some() && content_results.is_empty() {
            let item = LauncherItem {
                id: u64::MAX - 61,
                title: "未找到匹配的文本内容".to_owned(),
                subtitle: "仅扫描常用及自定义目录中的文本/代码文件（≤512 KiB）".to_owned(),
                description: String::new(),
                group: "文件内容".to_owned(),
                icon_text: "文".to_owned(),
                icon_kind: "content".to_owned(),
                accent: 2,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            };
            let placeholder = SearchResult {
                item: item.clone(),
                action: Action::OpenSearchFoldersFile,
                plugin_id: None,
                telemetry_id: None,
                secondary_actions: Vec::new(),
            };
            state_ref.current_results = vec![placeholder];
            state_ref.more_scopes.clear();
            state_ref.source_hints.clear();
            state_ref.selected_key = Some(item.id);
            (
                vec![item],
                Some(u64::MAX - 61),
                "文件内容搜索 · 0 条匹配".to_owned(),
                primary_chips,
                sub_chips,
                active_label,
                scope_placeholder,
            )
        } else {
            let mut merged = if explicit_content.is_some() || active_scope_id == "files:content" {
                content_results
            } else {
                let mut combined = state_ref
                    .scope_registry
                    .filter_results(&state_ref.full_results, "files");
                combined.extend(content_results);
                combined
            };
            merged.truncate(state_ref.settings.results.limit);
            let (rows, more_scopes) = rows_for_search_results(
                &merged,
                &state_ref.settings,
                &state_ref.scope_registry,
                active_scope_id,
            );
            let selected = first_selectable_key(&rows);
            let merged_len = merged.len();
            state_ref.current_results = merged;
            state_ref.more_scopes = more_scopes;
            state_ref.source_hints.clear();
            state_ref.selected_key = selected;
            let status = if explicit_content.is_some() {
                format!("文件内容搜索 · 找到 {hit_count} 个文件")
            } else {
                format!("文件搜索 · 共 {merged_len} 项（含 {hit_count} 个内容匹配）")
            };
            (
                rows,
                selected,
                status,
                primary_chips,
                sub_chips,
                active_label,
                scope_placeholder,
            )
        }
    };
    view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
    view.set_rows(rows, selected_key);
    view.set_status(&status);
    view.request_redraw();
}
