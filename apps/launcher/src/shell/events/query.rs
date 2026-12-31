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
    if let Some(needle) = explicit_content {
        cancel_pending_content_scan(&mut state);
        let plan = prepare_explicit_content_search(&mut state, needle);
        stop_dynamic_query_timer(&state);
        let ExplicitContentPlan {
            needle,
            next_generation,
            cancel_flag,
            should_spawn_worker,
            rows,
            selected_key,
            primary_chips,
            sub_chips,
            active_label,
            scope_placeholder,
            too_short,
        } = plan;
        if should_spawn_worker {
            spawn_content_search_worker(view.files_handle(), next_generation, cancel_flag, needle);
        }
        let active_id = state.active_scope_id.clone();
        view.set_scope_state(
            &active_id,
            &active_label,
            &scope_placeholder,
            primary_chips,
            sub_chips,
        );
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
    state
        .perf
        .record_query(duration_micros(query_started.elapsed()));

    let active_id = state.active_scope_id.clone();
    view.set_scope_state(
        &active_id,
        &active_label,
        &scope_placeholder,
        primary_chips,
        sub_chips,
    );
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
    drop(state);
    sync_clipboard_tab(&view, &state_owner);
    // Lazy sources are driven by the resolved scope: global "全部" only runs
    // configured hot sources, while files/processes/windows only refresh when
    // the query routes to their scope.
    schedule_scope_source_refreshes(&view, &state_owner, false);
    // Implicit content scans are gated to the files/content scopes (or when
    // 文件内容 is explicitly enabled for global search).
    schedule_content_scan_for_query(&view, &state_owner);
}

pub(crate) fn on_row_selected(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>, key: u64) {
    let had_panel = {
        let mut state_ref = state.borrow_mut();
        select_result_in_state(&mut state_ref, key)
    };
    if let Some(view) = weak_view.upgrade() {
        let state_ref = state.borrow();
        if state_ref.active_scope_id == "clipboard" {
            let index = state_ref
                .selected_key
                .and_then(|selected| {
                    state_ref
                        .current_results
                        .iter()
                        .position(|result| !result.item.is_header && result.item.id == selected)
                })
                .map_or(-1, |index| index as i32);
            view.set_clipboard_tab_selected_row(index);
        }
        drop(state_ref);
        if had_panel && view.is_actions_open() {
            view.close_actions();
        }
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
            true
        } else {
            false
        }
    };
    if reset_scope {
        refresh_current_view(&view, state);
    } else {
        let _ = view.hide_and_restore_foreground();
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
                (Some(_), true) => "剪贴板历史已开启 · 持久保存".to_owned(),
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
                // A cached snapshot and the fresh scan can arrive in the same
                // batch; keep the first occurrence of each file id.
                let mut seen = std::collections::HashSet::new();
                let mut files = files;
                files.retain(|file| seen.insert(file.id));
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
    refresh_current_view_debounced(&view, state);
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
        refresh_current_view_debounced(&view, state);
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
            refresh_current_view_debounced(&view, state);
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
        refresh_current_view_debounced(&view, state);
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
    let Some(ContentHitsPlan {
        rows,
        selected_key,
        status,
        primary_chips,
        sub_chips,
        active_label,
        scope_placeholder,
        had_action_panel,
    }) = apply_content_hits(&mut state.borrow_mut(), hits)
    else {
        return;
    };
    let active_id = state.borrow().active_scope_id.clone();
    if should_close_action_overlay(had_action_panel, view.is_actions_open()) {
        view.close_actions();
    }
    view.set_scope_state(
        &active_id,
        &active_label,
        &scope_placeholder,
        primary_chips,
        sub_chips,
    );
    view.set_rows(rows, selected_key);
    view.set_status(&status);
    sync_clipboard_tab(&view, state);
    view.request_redraw();
}
