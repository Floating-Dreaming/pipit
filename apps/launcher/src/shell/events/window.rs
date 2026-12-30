//! Tray, launcher visibility, scope-activation, and open-path failure events.
use super::prelude::*;
pub(crate) fn on_launcher_hidden(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let view = weak_view.upgrade();
    let mut state_ref = state.borrow_mut();
    state_ref.content_cancel.store(true, Ordering::Relaxed);
    invalidate_action_panel(view.as_ref(), &mut state_ref);
    state_ref.plugin_service.reap_idle();
    // Hidden launchers should not keep inline worker processes resident.
    state_ref.plugin_service.release_idle_workers();
    let cancelled_pending = {
        let mut fields = dynamic_query_fields(&mut state_ref);
        let cancelled = fields.cancel_pending().is_some();
        if cancelled {
            // Hiding cancels the pending debounce; reset the snapshot so
            // the next show re-evaluates instead of staying empty.
            fields.reset_snapshot();
            fields.reset_inline();
        }
        cancelled
    };
    if cancelled_pending {
        stop_dynamic_query_timer(&state_ref);
    }
    let windows_page_open = matches!(state_ref.active_page, Some(ActivePage::Windows { .. }));
    if session::should_clear_volatile_on_hide(windows_page_open)
        && let SearchBackend::Commands(catalog) = &mut state_ref.backend
    {
        catalog.clear_volatile();
    }
    if !state_ref.settings.preserve_session {
        state_ref.active_page = None;
        state_ref.active_tool = None;
        state_ref.query.clear();
        state_ref.active_scope_id = "all".to_owned();
        state_ref.visible_primary_scope_ids.clear();
        state_ref.visible_sub_scope_ids.clear();
        state_ref.full_results.clear();
        state_ref.full_results.shrink_to_fit();
        state_ref.full_results_query.clear();
        state_ref.current_results.clear();
        state_ref.current_results.shrink_to_fit();
        state_ref.more_scopes.clear();
        state_ref.source_hints.clear();
        state_ref.content_hit_count = 0;
        state_ref.content_hits.clear();
        dynamic_query_fields(&mut state_ref).clear_session();
        stop_dynamic_query_timer(&state_ref);
    }
}

pub(crate) fn on_launcher_shown(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let (reset_tool, active_page_kind, should_refresh_files, file_in_flight) = {
        let mut state_ref = state.borrow_mut();
        let preserve = state_ref.settings.preserve_session;
        let reset_tool = if preserve {
            false
        } else {
            state_ref.active_page = None;
            state_ref.active_scope_id = "all".to_owned();
            let had_tool = state_ref.active_tool.take().is_some();
            if had_tool {
                state_ref.query.clear();
            }
            dynamic_query_fields(&mut state_ref).clear_session();
            stop_dynamic_query_timer(&state_ref);
            had_tool
        };
        let active_page_kind = match &state_ref.active_page {
            Some(ActivePage::Windows { .. }) => Some("windows"),
            Some(ActivePage::Clipboard { .. }) => Some("clipboard"),
            Some(ActivePage::Json { .. }) => Some("json"),
            Some(ActivePage::Diff { .. }) => Some("diff"),
            Some(ActivePage::PluginList { .. }) => Some("plugin_list"),
            Some(ActivePage::PluginDetail { .. }) => Some("plugin_detail"),
            Some(ActivePage::DynamicDetail { .. }) => Some("plugin_dynamic_detail"),
            None => None,
        };
        let now = Instant::now();
        let should_refresh_files = session::should_refresh_files(
            state_ref.settings.plugins.files,
            state_ref.file_refresh_in_flight.load(Ordering::Relaxed),
            state_ref.last_file_refresh,
            now,
        );
        if should_refresh_files {
            state_ref.last_file_refresh = Some(now);
            state_ref
                .file_refresh_in_flight
                .store(true, Ordering::Relaxed);
        }
        (
            reset_tool,
            active_page_kind,
            should_refresh_files,
            Arc::clone(&state_ref.file_refresh_in_flight),
        )
    };
    if reset_tool {
        view.set_active_tool("", "");
        view.set_query_with_cursor("", 0);
    }
    apply_current_theme(&view, state);
    match active_page_kind {
        Some("windows") => {
            schedule_volatile_refresh_if_needed(&view, &mut state.borrow_mut());
            refresh_page_dynamic(&view, state);
        }
        Some("clipboard") => {
            refresh_page_dynamic(&view, state);
        }
        Some("json") | Some("diff") | Some("plugin_dynamic_detail") => {}
        _ => {
            refresh_current_view(&view, state);
        }
    }
    if should_refresh_files {
        let files_handle = view.files_handle();
        let thread_in_flight = Arc::clone(&file_in_flight);
        if let Err(error) = std::thread::Builder::new()
            .name("pipit-file-incremental".to_owned())
            .spawn(move || {
                let files = file_index::scan_common_files(3_000)
                    .into_iter()
                    .take(300)
                    .map(|file| pipit_ui::FileHit {
                        id: file.id,
                        name: file.name,
                        path: file.path.to_string_lossy().into_owned(),
                        group: file.group,
                        is_directory: file.is_directory,
                        is_app: false,
                        icon: None,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_appended(files);
                thread_in_flight.store(false, Ordering::Relaxed);
            })
        {
            file_in_flight.store(false, Ordering::Relaxed);
            eprintln!("pipit: unable to refresh file snapshot: {error}");
        }
    }
}

pub(crate) fn on_tray_quick_item_activated(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
) {
    if let Some(view) = weak_view.upgrade() {
        activate_tray_quick_item(&view, state, &id);
    }
}

pub(crate) fn on_launcher_shown_with_scope(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    scope_id: String,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    view.set_active_tool("", "");
    let normalized = {
        let mut state_ref = state.borrow_mut();
        state_ref.active_page = None;
        state_ref.active_tool = None;
        state_ref.query.clear();
        let target = state_ref.scope_registry.normalize_scope_id(&scope_id);
        state_ref.active_scope_id = target.clone();
        target
    };
    apply_current_theme(&view, state);
    if normalized == "content" {
        super::handle_ui_event(
            weak_view,
            state,
            UiEvent::QueryEdited {
                text: String::new(),
                at: Instant::now(),
            },
        );
    } else {
        refresh_current_view(&view, state);
    }
}

pub(crate) fn on_open_path_failed(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    path: String,
    error: String,
) {
    if let Some(view) = weak_view.upgrade() {
        handle_open_path_failure(&view, state, &path, &error);
    }
}
