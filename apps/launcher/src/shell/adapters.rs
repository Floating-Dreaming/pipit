//! Shell adapters: view/platform-facing functions moved out of main.rs.
//! They hold Slint/platform handles and delegate domain logic to `kernel/`.

use crate::devtools;

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::AppState;
use crate::cli::PluginSubcommand;
use crate::commands::{Action, WindowLayout};
use crate::context_actions::{CONTEXT_ACTION_STALE_MESSAGE, ContextActionSnapshot};
use crate::dynamic_query::{DYNAMIC_QUERY_DEBOUNCE, DynamicQueryMode};
use crate::kernel::actions::*;
use crate::kernel::hotkeys::*;
use crate::kernel::navigation::*;
use crate::kernel::pages::*;
use crate::kernel::plugin_cli::*;
use crate::kernel::plugins::*;
use crate::kernel::query::*;
use crate::kernel::state::{ActivePage, SearchBackend, ToolQueryContext};
use crate::plugins::BuiltinPluginId;
use crate::quicklinks::QuickLink;
use crate::settings::AppSettings;
use crate::{
    content_search, context_actions, file_index, kernel, plugin_packages, plugin_pages,
    qrcode_view, scopes, session, theme, tray_menu,
};
use pipit_platform_windows::{
    GlobalHotkey, HotkeyCaptureEvent, HotkeyPlatform, HotkeyRegistrationError, HotkeySpec,
    hotkey_label_for, hotkey_modifier_hint, start_hotkey_capture,
};
use pipit_ui::{
    LauncherActivationHandle, LauncherHandle, LauncherPage, LauncherWindow, PageDiffLineItem,
    SettingsSnapshot, UiEvent,
};
use slint::{Timer, TimerMode};

/// Shell owns the Slint timer; stop it when the kernel reports that the
/// pending dynamic query debounce was cancelled/reset.
pub(crate) fn stop_dynamic_query_timer(state: &AppState) {
    if let Some(timer) = &state.dynamic_query_timer {
        timer.stop();
    }
}

/// After a kernel scoped-view refresh, the kernel no longer owns the Slint
/// timer: if no new debounce is pending, stop any leftover timer.
pub(crate) fn stop_stale_dynamic_query_timer(state: &AppState) {
    if state.dynamic_query_timer.is_some() && state.dynamic_query_debounce.pending_token().is_none()
    {
        stop_dynamic_query_timer(state);
    }
}

pub(crate) fn arm_dynamic_query_debounce(state: &mut AppState, owner: &Rc<RefCell<AppState>>) {
    let Some(token) = state.dynamic_query_debounce.pending_token() else {
        return;
    };
    let weak_state = Rc::downgrade(owner);
    let timer = state.dynamic_query_timer.get_or_insert_with(Timer::default);
    timer.start(TimerMode::SingleShot, DYNAMIC_QUERY_DEBOUNCE, move || {
        if let Some(state) = weak_state.upgrade() {
            let mut state_ref = state.borrow_mut();
            fire_dynamic_query_debounce(&mut state_ref, token);
        }
    });
}

pub(crate) fn developer_tools_enabled(state: &AppState) -> bool {
    // Retired host built-ins are disabled when the bundled plugin is absent.
    state
        .installed_plugins
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
        .is_some_and(|plugin| plugin.enabled)
}

pub(crate) fn apply_plain_query(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, query: &str) {
    {
        let mut state_ref = state.borrow_mut();
        state_ref.active_tool = None;
        state_ref.query = query.to_owned();
    }
    view.set_active_tool("", "");
    view.set_query_with_cursor(query, query.len());
}

pub(crate) fn dismiss_active_tool(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) -> bool {
    let previous_query = {
        let mut state_ref = state.borrow_mut();
        let Some(context) = state_ref.active_tool.take() else {
            return false;
        };
        let previous_query = context.previous_query;
        state_ref.query = previous_query.clone();
        state_ref.active_scope_id = context.previous_scope_id;
        state_ref.selected_key = None;
        previous_query
    };
    view.set_active_tool("", "");
    view.set_query_with_cursor(&previous_query, previous_query.len());
    true
}

/// Resolves an `Action::FillQuery` payload into a tool-token `(prefix, label)`.
///
/// Kernel tool tokens historically end with trailing whitespace (`base64 `).
/// Colon prefixes such as `g:` are also accepted (with any trailing whitespace
/// trimmed) and normalized to `prefix:` so the chip shows `g:` and typed
/// arguments concatenate directly as `g:query`.
pub(crate) fn fill_query_tool_token(prefix: &str) -> Option<(String, String)> {
    let trimmed = prefix.trim_end();
    if let Some(label) = trimmed
        .strip_suffix('：')
        .or_else(|| trimmed.strip_suffix(':'))
    {
        let label = label.trim();
        if !label.is_empty() {
            let friendly = tool_prefix_label(trimmed).unwrap_or(label);
            return Some((format!("{label}:"), friendly.to_owned()));
        }
    }
    tool_prefix_label(prefix).map(|label| (prefix.to_owned(), label.to_owned()))
}

pub(crate) fn enter_tool_token(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    prefix: &str,
    label: &str,
) {
    {
        let mut state_ref = state.borrow_mut();
        let previous_query = std::mem::take(&mut state_ref.query);
        let previous_scope_id = std::mem::replace(&mut state_ref.active_scope_id, "all".to_owned());
        state_ref.query = prefix.to_owned();
        state_ref.content_cancel.store(true, Ordering::Relaxed);
        state_ref.selected_key = None;
        state_ref.active_tool = Some(ToolQueryContext {
            prefix: prefix.to_owned(),
            label: label.to_owned(),
            previous_query,
            previous_scope_id,
        });
    }
    view.set_active_tool(prefix, label);
    view.set_query_with_cursor("", 0);
    refresh_current_view(view, state);
    let status = status_for_state(&state.borrow());
    view.set_status(&status);
    view.request_redraw();
}

pub(crate) fn register_scope_hotkey(
    activation: &LauncherActivationHandle,
    scope_id: &str,
    spec: HotkeySpec,
) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    let activation = activation.clone();
    let scope_id = scope_id.to_owned();
    let result = pipit_platform_windows::register_spec(spec, move || {
        activation.show_with_scope(scope_id.clone());
    });
    if let Err(error) = &result {
        crate::crash_log::log_event(
            "hotkey.register_failed",
            &format!("code={}", crate::crash_log::hotkey_error_code(error)),
        );
    }
    result
}

pub(crate) fn rebuild_scopes_and_hotkeys(
    state: &Rc<RefCell<AppState>>,
    reregister_hotkeys: bool,
) -> Vec<(String, String)> {
    let (bindings, activation, old_guards) = {
        let mut state_ref = state.borrow_mut();
        let reg = scopes::ScopeRegistry::build_with_cache(
            &state_ref.installed_plugins,
            &state_ref.settings,
            &state_ref.plugin_settings_cache,
        );
        state_ref.active_scope_id = reg.normalize_scope_id(&state_ref.active_scope_id);
        let bindings = if reregister_hotkeys {
            let mut list = Vec::new();
            let mut keys: Vec<(&String, &HotkeySpec)> =
                state_ref.settings.scope_hotkeys.iter().collect();
            keys.sort_by_key(|(k, _)| *k);
            for (scope_id, spec) in keys {
                if reg.contains(scope_id) {
                    list.push((scope_id.clone(), *spec));
                }
            }
            Some(list)
        } else {
            None
        };
        let old = if reregister_hotkeys {
            std::mem::take(&mut state_ref.scope_hotkeys_guards)
        } else {
            HashMap::new()
        };
        state_ref.scope_registry = reg;
        (bindings, state_ref.activation_handle.clone(), old)
    };

    let Some(bindings) = bindings else {
        return Vec::new();
    };
    let expected: HashMap<String, HotkeySpec> = bindings.iter().cloned().collect();
    let platform = HotkeyPlatform::current();
    let (new_guards, warnings) = sync_scope_hotkeys(
        old_guards,
        bindings,
        |guard| guard.spec(),
        |scope_id, spec| register_scope_hotkey(&activation, scope_id, spec),
        platform,
    );
    let active_scope_ids: Vec<String> = new_guards
        .iter()
        .filter(|(scope_id, guard)| {
            expected
                .get(*scope_id)
                .is_some_and(|spec| guard.spec() == *spec)
        })
        .map(|(scope_id, _)| scope_id.clone())
        .collect();
    state.borrow_mut().scope_hotkeys_guards = new_guards;
    let migration_candidate = {
        let state_ref = state.borrow();
        let mut candidate = state_ref.settings.clone();
        let mut changed = false;
        for scope_id in &active_scope_ids {
            if candidate.scope_hotkey_needs_migration(scope_id) {
                candidate.mark_scope_hotkey_migrated(scope_id);
                changed = true;
            }
        }
        changed.then_some(candidate)
    };
    if let Some(candidate) = migration_candidate {
        match candidate.save() {
            Ok(()) => state.borrow_mut().settings = candidate,
            Err(error) => eprintln!("pipit: unable to persist migrated scope hotkeys: {error}"),
        }
    }
    for (scope_id, warning) in &warnings {
        eprintln!("pipit: scope hotkey `{scope_id}` warning: {warning}");
    }
    warnings
}

pub(crate) fn activate_row(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    let activation = {
        let state_ref = state.borrow();
        row_activation_target(key, &state_ref.source_hints, &state_ref.more_scopes)
    };
    match activation {
        RowActivationTarget::SourceHint(scope_key) => {
            if view.is_actions_open() {
                view.close_actions();
            }
            select_scope(view, state, &scope_key);
            return;
        }
        RowActivationTarget::BrowseScope(scope_key) => {
            let had_panel = {
                let mut state = state.borrow_mut();
                select_result_in_state(&mut state, key)
            };
            if should_close_action_overlay(had_panel, view.is_actions_open()) {
                view.close_actions();
            }
            select_scope(view, state, &scope_key);
            return;
        }
        RowActivationTarget::Result => {}
    }
    let (action, had_panel) = {
        let mut state = state.borrow_mut();
        let had_panel = select_result_in_state(&mut state, key);
        let action = state
            .current_results
            .iter()
            .find(|result| result.item.id == key)
            .map(|result| result.action.clone());
        (action, had_panel)
    };
    if should_close_action_overlay(had_panel, view.is_actions_open()) {
        view.close_actions();
    }

    if let Some(action) = action {
        execute_action(action, view, state, key);
    } else {
        view.set_status("演示数据项 · 不执行真实动作");
        view.request_redraw();
    }
}

pub(crate) fn invalidate_action_panel(view: Option<&LauncherWindow>, state: &mut AppState) -> bool {
    let had_panel = clear_action_panel(state);
    if let Some(view) = view
        && should_close_action_overlay(had_panel, view.is_actions_open())
    {
        view.close_actions();
    }
    had_panel
}

pub(crate) fn window_row_id(hwnd: isize) -> u64 {
    hwnd as usize as u64
}

pub(crate) fn hwnd_from_row_id(id: u64) -> isize {
    id as usize as isize
}

pub(crate) fn windows_window_access() -> bool {
    #[cfg(target_os = "macos")]
    {
        pipit_platform_windows::window_access()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub(crate) fn windows_page_model(
    state: &AppState,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
) -> (LauncherPage, Option<u64>) {
    let windows = match &state.backend {
        SearchBackend::Commands(catalog) => catalog.window_entries(),
        SearchBackend::Demo(_) => &[],
    };
    let rows = windows
        .iter()
        .map(|window| kernel::pages::WindowRowView {
            id: window_row_id(window.hwnd),
            title: &window.title,
            process_name: &window.process_name,
        })
        .collect::<Vec<_>>();
    kernel::pages::windows_page_model_for_rows(
        &rows,
        windows.len(),
        filter,
        selected,
        status,
        windows_window_access(),
    )
}

pub(crate) fn close_active_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    state.borrow_mut().active_page = None;
    view.close_page();
}

pub(crate) fn set_page_status(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, message: &str) {
    match &mut state.borrow_mut().active_page {
        Some(ActivePage::Json { status, .. }) | Some(ActivePage::Diff { status, .. }) => {
            *status = message.to_owned();
        }
        Some(ActivePage::Clipboard { status, .. })
        | Some(ActivePage::Windows { status, .. })
        | Some(ActivePage::PluginList { status, .. })
        | Some(ActivePage::PluginDetail { status, .. })
        | Some(ActivePage::DynamicDetail { status, .. }) => {
            *status = message.to_owned();
        }
        None => {}
    }
    view.set_status(message);
    refresh_page_dynamic(view, state);
}

pub(crate) fn update_diff_status(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    status: &str,
    output_is_error: bool,
) {
    {
        let mut state_ref = state.borrow_mut();
        if let Some(ActivePage::Diff {
            status: slot,
            output_is_error: error_slot,
            ..
        }) = &mut state_ref.active_page
        {
            *slot = status.to_owned();
            *error_slot = output_is_error;
        }
    }
    view.set_status(status);
    refresh_page_dynamic(view, state);
}

pub(crate) fn pick_text_file_for_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    title: &str,
) -> Option<PathBuf> {
    let should_suppress = state.borrow().settings.hide_on_focus_lost;
    if should_suppress {
        view.begin_native_dialog();
    }
    let picked = pipit_platform_windows::pick_text_file(title);
    view.finish_native_dialog();
    picked
}

pub(crate) fn refresh_page_dynamic(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let current = state.borrow().active_page.clone();
    let Some(current) = current else {
        return;
    };
    match current {
        ActivePage::Json {
            status,
            output_is_error,
        } => {
            let page = json_page(
                view.page_input_a(),
                view.page_output(),
                status,
                output_is_error,
            );
            view.update_page_dynamic(&page);
        }
        ActivePage::Diff {
            diff_lines,
            added,
            removed,
            output,
            status,
            output_is_error,
        } => {
            let page = diff_page(
                view.page_input_a(),
                view.page_input_b(),
                output,
                status,
                output_is_error,
                DiffViewData {
                    lines: diff_lines,
                    added,
                    removed,
                },
            );
            view.update_page_dynamic(&page);
        }
        ActivePage::Clipboard {
            filter,
            selected,
            status,
        } => {
            let (page, effective_selected) = {
                let state_ref = state.borrow();
                clipboard_page_model(
                    &state_ref,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            if let Some(ActivePage::Clipboard {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::Windows {
            filter,
            selected,
            status,
        } => {
            let (page, effective_selected) = {
                let state_ref = state.borrow();
                windows_page_model(
                    &state_ref,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            if let Some(ActivePage::Windows {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            status,
        } => {
            let model = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            let Some((page, effective_selected)) = model else {
                close_active_page(view, state);
                return;
            };
            if let Some(ActivePage::PluginList {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::PluginDetail {
            plugin_id,
            page_id,
            status,
        } => {
            let model = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    "",
                    None,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            let Some((page, _)) = model else {
                close_active_page(view, state);
                return;
            };
            view.update_page_dynamic(&page);
        }
        ActivePage::DynamicDetail {
            plugin_name,
            resolved_scope_id,
            detail,
            actions,
            status,
            ..
        } => {
            let scope_label = {
                let state_ref = state.borrow();
                dynamic_detail_scope_label(&state_ref.scope_registry, &resolved_scope_id)
            };
            let page = dynamic_detail_page(&plugin_name, &scope_label, &detail, &actions, &status);
            view.update_page_dynamic(&page);
        }
    }
}

pub(crate) fn handle_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    let active = state.borrow().active_page.clone();
    match active {
        Some(ActivePage::Json { .. }) => handle_json_page_action(view, state, key),
        Some(ActivePage::Diff { .. }) => handle_diff_page_action(view, state, key),
        Some(ActivePage::Clipboard { .. }) => handle_clipboard_page_action(view, state, key),
        Some(ActivePage::Windows { .. }) => handle_windows_page_action(view, state, key),
        Some(ActivePage::PluginList {
            plugin_id, page_id, ..
        })
        | Some(ActivePage::PluginDetail {
            plugin_id, page_id, ..
        }) => {
            let resolved = {
                let state_ref = state.borrow();
                plugin_pages::resolve_page_toolbar_action(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    key,
                )
            };
            if let Some(action) = resolved {
                execute_action(action, view, state, 0);
            }
        }
        Some(ActivePage::DynamicDetail { .. }) => {
            if let Some(index) = detail_action_index(key) {
                handle_dynamic_detail_action(view, state, index);
            }
        }
        None => {}
    }
}

/// Scope label shown in the detail title when the plugin leaves `title`
/// empty. Must stay identical between the initial page build and every
/// refresh (`refresh_page_dynamic`).
pub(crate) fn dynamic_detail_scope_label(
    registry: &scopes::ScopeRegistry,
    resolved_scope_id: &str,
) -> String {
    registry
        .get(resolved_scope_id)
        .map(|scope| scope.label.clone())
        .unwrap_or_default()
}

/// The result key used to record frecency/history for a dynamic detail
/// action. Never 0: detail actions belong to the result that opened the page.
pub(crate) fn dynamic_detail_result_key(active_page: &Option<ActivePage>) -> u64 {
    match active_page {
        Some(ActivePage::DynamicDetail { result_key, .. }) => *result_key,
        _ => 0,
    }
}

pub(crate) fn handle_dynamic_detail_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let (plugin_id, spec, snapshot_current, result_key) = {
        let state_ref = state.borrow();
        let result_key = dynamic_detail_result_key(&state_ref.active_page);
        let Some(ActivePage::DynamicDetail {
            plugin_id,
            resolved_scope_id,
            raw_scope_id,
            query,
            actions,
            ..
        }) = &state_ref.active_page
        else {
            return;
        };
        let Some(action) = actions.get(index) else {
            return;
        };
        let expected_scope = format!("{plugin_id}:{raw_scope_id}");
        let current = *resolved_scope_id == state_ref.dynamic_plugin_scope_id
            && expected_scope == state_ref.active_scope_id
            && *query == state_ref.dynamic_plugin_query;
        (plugin_id.clone(), action.spec.clone(), current, result_key)
    };
    if !snapshot_current {
        set_page_status(view, state, "详情已过期，请重新查询");
        return;
    }
    let Some(package) = state
        .borrow()
        .installed_plugins
        .iter()
        .find(|plugin| plugin.enabled && plugin.package.id == plugin_id)
        .map(|plugin| plugin.package.clone())
    else {
        set_page_status(view, state, "插件已停用或已卸载");
        return;
    };
    let action = match map_dynamic_action_spec(&package, &spec) {
        Ok(action) => action,
        Err(error) => {
            set_page_status(view, state, &format!("动作不可执行：{error}"));
            return;
        }
    };
    match action {
        Action::CopyText(text) => {
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => set_page_status(view, state, &format!("已复制{}", spec.label)),
                Err(error) => set_page_status(view, state, &format!("无法复制：{error}")),
            }
        }
        Action::OpenUri(uri) => {
            execute_action(Action::OpenUri(uri), view, state, result_key);
        }
        Action::Notify { title, body } => {
            let _ = pipit_platform_windows::show_notification(&title, &body);
            set_page_status(view, state, "已发送通知");
        }
        Action::DynamicEnterScope {
            plugin_id,
            scope_id,
        } => {
            execute_dynamic_enter_scope(view, state, &plugin_id, &scope_id);
        }
        Action::DynamicRetryQuery { plugin_id } => {
            execute_dynamic_retry_query(view, state, &plugin_id);
        }
        Action::OpenPluginSettings { plugin_id } => {
            open_plugin_settings_page(view, state, &plugin_id);
        }
        Action::PluginCommand {
            plugin_id,
            command_id,
            argument,
        } => {
            queue_plugin_command(view, state, &plugin_id, &command_id, &argument);
            let still_detail = matches!(
                state.borrow().active_page,
                Some(ActivePage::DynamicDetail { .. })
            );
            if still_detail {
                set_page_status(view, state, "插件正在执行…");
            }
        }
        _ => set_page_status(view, state, "动作不可执行"),
    }
}

pub(crate) fn handle_page_block_copy(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let candidate = {
        let state_ref = state.borrow();
        let Some(ActivePage::DynamicDetail { detail, .. }) = &state_ref.active_page else {
            return;
        };
        detail_copyable_block(detail, index)
            .map(|(label, text)| (label.to_owned(), text.to_owned()))
    };
    let Some((label, text)) = candidate else {
        return;
    };
    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
        Ok(()) => set_page_status(view, state, &format!("已复制{label}")),
        Err(error) => set_page_status(view, state, &format!("无法复制：{error}")),
    }
}

pub(crate) fn open_dynamic_detail(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    result_key: u64,
) {
    let prepared = {
        let state_ref = state.borrow();
        let Some(result) = state_ref
            .current_results
            .iter()
            .find(|result| result.item.id == result_key)
        else {
            drop(state_ref);
            view.set_status("当前结果已失效");
            view.request_redraw();
            return;
        };
        if result.plugin_id.as_deref() != Some(plugin_id) {
            drop(state_ref);
            view.set_status("当前结果不属于该插件");
            view.request_redraw();
            return;
        }
        let Some(owner) = state_ref
            .dynamic_plugin_owner
            .as_ref()
            .filter(|owner| owner.package.id == plugin_id)
            .cloned()
        else {
            drop(state_ref);
            view.set_status("当前插件结果已失效");
            view.request_redraw();
            return;
        };
        let resolved = state_ref
            .scope_registry
            .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
        if resolved.scope_id != state_ref.dynamic_plugin_scope_id
            || resolved.effective_query != state_ref.dynamic_plugin_query
        {
            drop(state_ref);
            view.set_status("详情已过期，请重新查询");
            view.request_redraw();
            return;
        }
        let raw_scope_id = match state_ref
            .scope_registry
            .get(&resolved.scope_id)
            .map(|scope| &scope.provider)
        {
            Some(scopes::ScopeProvider::PluginScoped { scope_id, .. }) => scope_id.clone(),
            _ => {
                drop(state_ref);
                view.set_status("当前作用域没有可用的插件详情");
                view.request_redraw();
                return;
            }
        };
        let Some(index) = dynamic_result_index(result_key) else {
            drop(state_ref);
            view.set_status("当前结果没有详情");
            view.request_redraw();
            return;
        };
        let Some(detail) = state_ref
            .dynamic_plugin_items
            .get(index)
            .and_then(|item| item.detail.clone())
        else {
            drop(state_ref);
            view.set_status("当前结果没有详情");
            view.request_redraw();
            return;
        };
        let scope_label = state_ref
            .scope_registry
            .get(&resolved.scope_id)
            .map(|scope| scope.label.clone())
            .unwrap_or_default();
        let plugin_name = owner.package.name.clone();
        let status = format!("{plugin_name} · Esc 返回");
        let actions = detail.actions.clone();
        let page = dynamic_detail_page(&plugin_name, &scope_label, &detail, &actions, &status);
        let active_page = ActivePage::DynamicDetail {
            plugin_id: plugin_id.to_owned(),
            plugin_name,
            result_key,
            resolved_scope_id: resolved.scope_id.clone(),
            raw_scope_id,
            query: resolved.effective_query.clone(),
            detail,
            actions,
            status: status.clone(),
        };
        (active_page, page)
    };
    let (active_page, page) = prepared;
    state.borrow_mut().active_page = Some(active_page);
    view.set_status(&page.status);
    view.show_page(page);
}

pub(crate) fn close_dynamic_detail_if_open(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
) -> bool {
    let open = matches!(
        state.borrow().active_page,
        Some(ActivePage::DynamicDetail { .. })
    );
    if open {
        state.borrow_mut().active_page = None;
        view.close_page();
    }
    open
}

pub(crate) fn execute_dynamic_enter_scope(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    raw_scope_id: &str,
) {
    let target = {
        let state_ref = state.borrow();
        let current = current_dynamic_plugin_id(&state_ref);
        match dynamic_enter_scope_target(
            current.as_deref(),
            &state_ref.installed_plugins,
            &state_ref.scope_registry,
            plugin_id,
            raw_scope_id,
        ) {
            Ok(full) => full,
            Err(message) => {
                drop(state_ref);
                view.set_status(message);
                view.request_redraw();
                return;
            }
        }
    };
    close_dynamic_detail_if_open(view, state);
    select_scope(view, state, &target);
}

pub(crate) fn execute_dynamic_retry_query(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
) {
    if current_dynamic_plugin_id(&state.borrow()).as_deref() != Some(plugin_id) {
        view.set_status("只能重试当前插件的查询");
        view.request_redraw();
        return;
    }
    retry_dynamic_query(view, state);
}

pub(crate) fn retry_dynamic_query(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    close_dynamic_detail_if_open(view, state);
    let prepared = {
        let mut state_ref = state.borrow_mut();
        prepare_dynamic_retry(&mut state_ref)
    };
    let Some((_plugin, _request)) = prepared else {
        view.set_status("当前没有可重试的动态查询");
        view.request_redraw();
        return;
    };
    refresh_current_view_with_mode(view, state, true, DynamicQueryMode::Retry);
    view.set_status("正在重新查询…");
    view.request_redraw();
}

pub(crate) fn handle_json_page_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
) {
    if !developer_tools_enabled(&state.borrow()) {
        close_active_page(view, state);
        return;
    }
    if key == "close" {
        close_active_page(view, state);
        return;
    }
    let mut input = view.page_input_a();
    let mut output = view.page_output();
    let status: String;
    let mut output_is_error = false;
    match key {
        "format" | "minify" => match devtools::json_format(&input, key == "minify") {
            Ok(result) => {
                let bytes = result.len();
                output = result;
                status = if key == "minify" {
                    format!("已压缩 JSON · {bytes} 字节")
                } else {
                    format!("已格式化 JSON · {bytes} 字节")
                };
            }
            Err(error) => {
                output = format!("JSON 错误：{error}");
                status = error;
                output_is_error = true;
            }
        },
        "validate" => match devtools::json_validate(&input) {
            Ok(message) => {
                output.clear();
                status = message;
            }
            Err(error) => {
                output = format!("JSON 错误：{error}");
                status = error;
                output_is_error = true;
            }
        },
        "escape" | "unescape" => {
            let result = if key == "escape" {
                devtools::json_escape(&input)
            } else {
                devtools::json_unescape(&input)
            };
            match result {
                Ok(result) => {
                    let chars = result.chars().count();
                    output = result;
                    status = if key == "escape" {
                        format!("转义完成 · {chars} 字符")
                    } else {
                        format!("去转义完成 · {chars} 字符")
                    };
                }
                Err(error) => {
                    output = format!("处理失败：{error}");
                    status = error;
                    output_is_error = true;
                }
            }
        }
        "pick_file" => {
            let Some(path) = pick_text_file_for_page(view, state, "选择 JSON 或文本文件")
            else {
                return;
            };
            match devtools::load_text_file(&path) {
                Ok(text) => {
                    let chars = text.chars().count();
                    input = text;
                    view.set_page_input_a(&input);
                    output.clear();
                    status = format!(
                        "已读取 {} · {chars} 字符",
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    );
                }
                Err(error) => {
                    output = format!("读取失败：{error}");
                    status = error;
                    output_is_error = true;
                }
            }
        }
        "clear" => {
            input.clear();
            output.clear();
            view.set_page_input_a("");
            status = "已清空输入与结果".to_owned();
        }
        "copy" => {
            if output.is_empty() {
                status = "暂无可复制的结果".to_owned();
                output_is_error = true;
            } else {
                match arboard::Clipboard::new()
                    .and_then(|mut clipboard| clipboard.set_text(output.clone()))
                {
                    Ok(()) => status = "已复制结果".to_owned(),
                    Err(error) => {
                        status = format!("无法复制结果：{error}");
                        output_is_error = true;
                    }
                }
            }
        }
        _ => return,
    }
    state.borrow_mut().active_page = Some(ActivePage::Json {
        status: status.clone(),
        output_is_error,
    });
    view.set_status(&status);
    let page = json_page(input, output, status, output_is_error);
    view.update_page_dynamic(&page);
}

pub(crate) fn handle_diff_page_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
) {
    if !developer_tools_enabled(&state.borrow()) {
        close_active_page(view, state);
        return;
    }
    match key {
        "close" => {
            close_active_page(view, state);
            return;
        }
        "clear" => {
            view.set_page_inputs("", "");
            let status = "已清空原文、对比文本与差异结果".to_owned();
            state.borrow_mut().active_page = Some(ActivePage::Diff {
                diff_lines: Vec::new(),
                added: 0,
                removed: 0,
                output: String::new(),
                status: status.clone(),
                output_is_error: false,
            });
            view.set_status(&status);
            let page = diff_page(
                String::new(),
                String::new(),
                String::new(),
                status,
                false,
                DiffViewData {
                    lines: Vec::new(),
                    added: 0,
                    removed: 0,
                },
            );
            view.update_page_dynamic(&page);
            return;
        }
        "copy" => {
            let output = view.page_output();
            if output.is_empty() {
                update_diff_status(view, state, "暂无可复制的差异 Patch", true);
                return;
            }
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(output)) {
                Ok(()) => update_diff_status(view, state, "已复制 unified git diff Patch", false),
                Err(error) => {
                    let message = format!("无法复制差异 Patch：{error}");
                    update_diff_status(view, state, &message, true);
                }
            }
            return;
        }
        "pick_left" | "pick_right" => {
            let title = if key == "pick_left" {
                "选择原始文本文件"
            } else {
                "选择对比文本文件"
            };
            let Some(path) = pick_text_file_for_page(view, state, title) else {
                return;
            };
            match devtools::load_text_file(&path) {
                Ok(text) => {
                    if key == "pick_left" {
                        view.set_page_input_a(&text);
                    } else {
                        view.set_page_input_b(&text);
                    }
                }
                Err(error) => {
                    {
                        let mut state_ref = state.borrow_mut();
                        if let Some(ActivePage::Diff {
                            diff_lines,
                            added,
                            removed,
                            output,
                            status,
                            output_is_error,
                        }) = &mut state_ref.active_page
                        {
                            diff_lines.clear();
                            *added = 0;
                            *removed = 0;
                            *output = format!("读取失败：{error}");
                            *status = error;
                            *output_is_error = true;
                        }
                    }
                    refresh_page_dynamic(view, state);
                    view.set_status("无法读取所选文件");
                    return;
                }
            }
        }
        "compare" => {}
        _ => return,
    }

    let input_a = view.page_input_a();
    let input_b = view.page_input_b();
    match devtools::diff_text(&input_a, &input_b) {
        Ok(result) => {
            let diff_lines = result
                .lines
                .iter()
                .map(|line| PageDiffLineItem {
                    old_line: line.old_line.map_or_else(String::new, |n| n.to_string()),
                    new_line: line.new_line.map_or_else(String::new, |n| n.to_string()),
                    marker: line.marker.to_owned(),
                    text: line.content.clone(),
                    tone: match line.tone {
                        devtools::DiffTone::Context => "context",
                        devtools::DiffTone::Added => "added",
                        devtools::DiffTone::Removed => "removed",
                        devtools::DiffTone::Meta => "meta",
                        devtools::DiffTone::Hunk => "hunk",
                    }
                    .to_owned(),
                })
                .collect::<Vec<_>>();
            let status = if result.added == 0 && result.removed == 0 {
                "两段文本完全一致，无差异".to_owned()
            } else {
                format!(
                    "git diff 完成 · 新增 {} 行 · 删除 {} 行",
                    result.added, result.removed
                )
            };
            let output = result.text;
            let added = result.added;
            let removed = result.removed;
            {
                let mut state_ref = state.borrow_mut();
                state_ref.active_page = Some(ActivePage::Diff {
                    diff_lines: diff_lines.clone(),
                    added,
                    removed,
                    output: output.clone(),
                    status: status.clone(),
                    output_is_error: false,
                });
            }
            view.set_status(&status);
            let page = diff_page(
                input_a,
                input_b,
                output,
                status,
                false,
                DiffViewData {
                    lines: diff_lines,
                    added,
                    removed,
                },
            );
            view.update_page_dynamic(&page);
        }
        Err(error) => {
            let output = format!("对比失败：{error}");
            {
                let mut state_ref = state.borrow_mut();
                state_ref.active_page = Some(ActivePage::Diff {
                    diff_lines: Vec::new(),
                    added: 0,
                    removed: 0,
                    output: output.clone(),
                    status: error.clone(),
                    output_is_error: true,
                });
            }
            view.set_status(&error);
            let page = diff_page(
                input_a,
                input_b,
                output,
                error,
                true,
                DiffViewData {
                    lines: Vec::new(),
                    added: 0,
                    removed: 0,
                },
            );
            view.update_page_dynamic(&page);
        }
    }
}

pub(crate) fn handle_clipboard_page_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
) {
    match key {
        "close" => close_active_page(view, state),
        "clear" => {
            {
                let mut state_ref = state.borrow_mut();
                state_ref.clipboard_entries.clear();
                state_ref.clipboard_sequence = 0;
                state_ref.status_hint = "剪贴板历史已清空".to_owned();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                    catalog.set_clipboard_entries(Vec::new());
                }
                if let Some(ActivePage::Clipboard {
                    selected, status, ..
                }) = &mut state_ref.active_page
                {
                    *selected = None;
                    *status = "剪贴板历史已清空".to_owned();
                }
            }
            let _ = pipit_platform_windows::clear_clipboard_store();
            clear_staged_clipboard_images();
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status("剪贴板历史已清空");
        }
        "unpin_all" => {
            {
                let mut state_ref = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                }
                if state_ref.clipboard_persist
                    && let Err(error) =
                        crate::shell::events::clipboard::persist_current_clipboard_store(
                            &state_ref.core,
                        )
                {
                    let message = format!("已取消固定，但本地密文更新失败：{error}");
                    if let Some(ActivePage::Clipboard { status, .. }) = &mut state_ref.active_page {
                        *status = message.clone();
                    }
                    drop(state_ref);
                    refresh_current_view(view, state);
                    refresh_page_dynamic(view, state);
                    view.set_status(&message);
                    return;
                }
                if let Some(ActivePage::Clipboard { status, .. }) = &mut state_ref.active_page {
                    *status = "已取消全部固定".to_owned();
                }
            }
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status("已取消全部固定");
        }
        "toggle_persist" => {
            let next = !state.borrow().clipboard_persist;
            toggle_clipboard_persist_setting(view, state, next);
            let message = if next {
                "已开启持久保存 · 文本记录会跨重启保留"
            } else {
                "已关闭持久保存 · 仅保留在当前会话"
            };
            if let Some(ActivePage::Clipboard { status, .. }) = &mut state.borrow_mut().active_page
            {
                *status = message.to_owned();
            }
            view.set_status(message);
            refresh_page_dynamic(view, state);
        }
        _ => {}
    }
}

pub(crate) fn apply_window_layout_result(hwnd: isize, layout: WindowLayout) -> Result<(), String> {
    // hwnd == 0 is the quick-search/layout-plugin convention for "the window
    // that was foreground before Pipit opened".
    let target = if hwnd == 0 {
        pipit_platform_windows::last_foreground_window()
    } else {
        hwnd
    };
    if target == 0 {
        return Err("找不到可用于窗口操作的目标窗口".to_owned());
    }
    match layout {
        WindowLayout::Maximize => pipit_platform_windows::maximize_window(target),
        WindowLayout::Minimize => pipit_platform_windows::minimize_window(target),
        WindowLayout::Restore => pipit_platform_windows::restore_window(target),
        WindowLayout::Left => pipit_platform_windows::snap_window_left(target),
        WindowLayout::Right => pipit_platform_windows::snap_window_right(target),
        WindowLayout::TopLeft => pipit_platform_windows::snap_window_top_left(target),
        WindowLayout::TopRight => pipit_platform_windows::snap_window_top_right(target),
        WindowLayout::Center => pipit_platform_windows::center_window_on_monitor(target),
        WindowLayout::Topmost => pipit_platform_windows::set_window_topmost(target, true),
        WindowLayout::UnpinTopmost => pipit_platform_windows::set_window_topmost(target, false),
    }
}

pub(crate) fn selected_window_hwnd(state: &Rc<RefCell<AppState>>) -> Option<isize> {
    let state_ref = state.borrow();
    let Some(ActivePage::Windows {
        filter, selected, ..
    }) = &state_ref.active_page
    else {
        return None;
    };
    let (page, effective) = windows_page_model(&state_ref, filter, *selected, None);
    page.rows
        .iter()
        .find(|row| Some(row.id) == effective)
        .map(|row| hwnd_from_row_id(row.id))
}

pub(crate) fn handle_windows_page_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
) {
    if key == "close" {
        close_active_page(view, state);
        return;
    }
    #[cfg(target_os = "macos")]
    if key == "accessibility" {
        if let Err(e) = pipit_platform_windows::open_settings_uri(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        ) {
            set_page_status(view, state, &e);
        }
        return;
    }
    let layout = match key {
        "maximize" => WindowLayout::Maximize,
        "minimize" => WindowLayout::Minimize,
        "restore" => WindowLayout::Restore,
        "left" => WindowLayout::Left,
        "right" => WindowLayout::Right,
        "top_left" => WindowLayout::TopLeft,
        "top_right" => WindowLayout::TopRight,
        "center" => WindowLayout::Center,
        "topmost" => WindowLayout::Topmost,
        "untopmost" => WindowLayout::UnpinTopmost,
        _ => return,
    };
    let Some(hwnd) = selected_window_hwnd(state) else {
        set_page_status(view, state, "请先选择一个可管理的窗口");
        return;
    };
    match apply_window_layout_result(hwnd, layout) {
        Ok(()) => {
            state.borrow_mut().active_page = None;
            let _ = view.hide();
        }
        Err(error) => {
            let message = match layout {
                WindowLayout::Topmost => format!("无法置顶窗口：{error}"),
                WindowLayout::UnpinTopmost => format!("无法取消窗口置顶：{error}"),
                _ => format!("无法调整窗口：{error}"),
            };
            set_page_status(view, state, &message);
        }
    }
}

pub(crate) fn handle_page_filter_edited(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    text: &str,
) {
    {
        let mut state_ref = state.borrow_mut();
        match &mut state_ref.active_page {
            Some(ActivePage::Clipboard {
                filter,
                selected,
                status,
            })
            | Some(ActivePage::Windows {
                filter,
                selected,
                status,
            })
            | Some(ActivePage::PluginList {
                filter,
                selected,
                status,
                ..
            }) => {
                *filter = text.to_owned();
                *selected = None;
                status.clear();
            }
            _ => return,
        }
    }
    refresh_page_dynamic(view, state);
    view.scroll_page_row(0);
}

pub(crate) fn handle_page_row_selected(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let id = {
                let state_ref = state.borrow();
                clipboard_page_model(&state_ref, &filter, selected, None)
                    .0
                    .rows
                    .get(index)
                    .map(|row| row.id)
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::Clipboard { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let id = {
                let state_ref = state.borrow();
                windows_page_model(&state_ref, &filter, selected, None)
                    .0
                    .rows
                    .get(index)
                    .map(|row| row.id)
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::Windows { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            ..
        } => {
            let id = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                )
                .and_then(|(page, _)| page.rows.get(index).map(|row| row.id))
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::PluginList { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        _ => {}
    }
}

pub(crate) fn handle_page_move_selection(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    delta: i32,
) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    let (rows, selected_row) = {
        let state_ref = state.borrow();
        match active {
            ActivePage::Clipboard {
                filter, selected, ..
            } => {
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                (page.rows, page.selected_row)
            }
            ActivePage::Windows {
                filter, selected, ..
            } => {
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                (page.rows, page.selected_row)
            }
            ActivePage::PluginList {
                plugin_id,
                page_id,
                filter,
                selected,
                ..
            } => {
                let Some((page, _)) = plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                ) else {
                    return;
                };
                (page.rows, page.selected_row)
            }
            _ => return,
        }
    };
    if rows.is_empty() {
        return;
    }
    let len = rows.len() as i32;
    let next = if selected_row < 0 {
        if delta >= 0 { 0 } else { len - 1 }
    } else {
        (selected_row + delta).rem_euclid(len)
    };
    let Some(row) = rows.get(next as usize) else {
        return;
    };
    let id = row.id;
    {
        let mut state_ref = state.borrow_mut();
        match &mut state_ref.active_page {
            Some(ActivePage::Clipboard { selected: slot, .. })
            | Some(ActivePage::Windows { selected: slot, .. })
            | Some(ActivePage::PluginList { selected: slot, .. }) => *slot = Some(id),
            _ => return,
        }
    }
    refresh_page_dynamic(view, state);
    view.scroll_page_row(next);
}

pub(crate) fn handle_page_detail_scroll(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    direction: i32,
    page: bool,
) {
    if matches!(
        state.borrow().active_page,
        Some(ActivePage::DynamicDetail { .. })
    ) {
        view.scroll_page_detail(direction, page);
    }
}

pub(crate) fn handle_page_row_activated(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let entry = {
                let state_ref = state.borrow();
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                state_ref
                    .clipboard_entries
                    .iter()
                    .find(|entry| entry.sequence == row.id)
                    .map(|entry| (entry.sequence, entry.payload.clone()))
            };
            let Some((sequence, payload)) = entry else {
                set_page_status(view, state, "该剪贴板条目已不存在");
                return;
            };
            match payload {
                pipit_protocol::view::ClipboardPayload::Text { text } => {
                    match arboard::Clipboard::new()
                        .and_then(|mut clipboard| clipboard.set_text(text))
                    {
                        Ok(()) => {
                            state.borrow_mut().active_page = None;
                            view.close_page();
                            let _ = view.hide();
                        }
                        Err(error) => {
                            let message = format!("无法复制到剪贴板：{error}");
                            set_page_status(view, state, &message);
                        }
                    }
                }
                pipit_protocol::view::ClipboardPayload::Image(_) => {
                    copy_clipboard_image_entry(view, state, sequence);
                }
            }
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let hwnd = {
                let state_ref = state.borrow();
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                hwnd_from_row_id(row.id)
            };
            state.borrow_mut().active_page = None;
            view.close_page();
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-focus-window".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::focus_window(hwnd);
                });
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            ..
        } => {
            let resolved = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                )
                .and_then(|(page, _)| page.rows.get(index).map(|row| row.id))
                .and_then(|item_id| {
                    plugin_pages::resolve_page_item_action(
                        &state_ref.installed_plugins,
                        &state_ref.plugin_settings_cache,
                        &plugin_id,
                        &page_id,
                        item_id,
                    )
                })
            };
            if let Some(action) = resolved {
                execute_action(action, view, state, 0);
            }
        }
        _ => {}
    }
}

pub(crate) fn handle_page_row_secondary_activated(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let sequence = {
                let state_ref = state.borrow();
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                row.id
            };
            let pinned = {
                let mut state_ref = state.borrow_mut();
                let pinned = if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    if catalog.is_clipboard_pinned(sequence) {
                        catalog.unpin_clipboard(sequence);
                        false
                    } else {
                        catalog.pin_clipboard(sequence);
                        true
                    }
                } else {
                    false
                };
                if state_ref.clipboard_persist
                    && let Err(error) =
                        crate::shell::events::clipboard::persist_current_clipboard_store(
                            &state_ref.core,
                        )
                {
                    if let Some(ActivePage::Clipboard {
                        status,
                        selected: slot,
                        ..
                    }) = &mut state_ref.active_page
                    {
                        *slot = Some(sequence);
                        *status = format!("已更新固定状态，但本地密文保存失败：{error}");
                    }
                    drop(state_ref);
                    refresh_current_view(view, state);
                    refresh_page_dynamic(view, state);
                    view.set_status(&format!("本地密文保存失败：{error}"));
                    return;
                }
                if let Some(ActivePage::Clipboard {
                    status,
                    selected: slot,
                    ..
                }) = &mut state_ref.active_page
                {
                    *slot = Some(sequence);
                    *status = if pinned {
                        "已固定该剪贴板条目".to_owned()
                    } else {
                        "已取消固定该剪贴板条目".to_owned()
                    };
                }
                pinned
            };
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status(if pinned {
                "已固定该剪贴板条目"
            } else {
                "已取消固定该剪贴板条目"
            });
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let hwnd = {
                let state_ref = state.borrow();
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                hwnd_from_row_id(row.id)
            };
            match apply_window_layout_result(hwnd, WindowLayout::Maximize) {
                Ok(()) => {
                    state.borrow_mut().active_page = None;
                    view.close_page();
                    let _ = view.hide();
                }
                Err(error) => {
                    let message = format!("无法最大化该窗口：{error}");
                    set_page_status(view, state, &message);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn open_json_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !developer_tools_enabled(&state.borrow()) {
        show_action_error(view, "开发转换工具插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let status = "粘贴 JSON 后按 Ctrl+Enter 格式化，也可校验、压缩、转义或去转义".to_owned();
    state.borrow_mut().active_page = Some(ActivePage::Json {
        status: status.clone(),
        output_is_error: false,
    });
    view.set_status(&status);
    view.show_page(json_page(String::new(), String::new(), status, false));
}

pub(crate) fn open_diff_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !developer_tools_enabled(&state.borrow()) {
        show_action_error(view, "开发转换工具插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let status = "粘贴左右文本后按 Ctrl+Enter 生成 git diff，也可读取本地 UTF-8 文件".to_owned();
    state.borrow_mut().active_page = Some(ActivePage::Diff {
        diff_lines: Vec::new(),
        added: 0,
        removed: 0,
        output: String::new(),
        status: status.clone(),
        output_is_error: false,
    });
    view.set_status(&status);
    view.show_page(diff_page(
        String::new(),
        String::new(),
        String::new(),
        status,
        false,
        DiffViewData {
            lines: Vec::new(),
            added: 0,
            removed: 0,
        },
    ));
}

/// Switches the main window's 剪贴板 scope tab on with an empty query so the
/// clipboard history renders inline below the search box (no secondary page).
pub(crate) fn open_clipboard_scope(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    if !state.borrow().settings.plugins.clipboard {
        show_action_error(view, "请先在设置中开启剪贴板历史插件".to_owned());
        return;
    }
    {
        let mut state_ref = state.borrow_mut();
        state_ref.query.clear();
        state_ref.active_tool = None;
    }
    view.set_active_tool("", "");
    view.set_query("");
    select_scope(view, state, "clipboard");
}

/// Keeps the inline 剪贴板 scope tab model in sync with current results.
pub(crate) fn sync_clipboard_tab(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let (rows, selected_row, persist, actions, summary, has_history) = {
        let state_ref = state.borrow();
        if state_ref.active_scope_id == "clipboard" && state_ref.settings.plugins.clipboard {
            let model = crate::kernel::pages::clipboard_tab_model(
                &state_ref.core,
                &state_ref.current_results,
            );
            let selected_row = model
                .rows
                .iter()
                .position(|row| row.selected)
                .map(|index| index as i32)
                .unwrap_or(if model.rows.is_empty() { -1 } else { 0 });
            (
                model.rows,
                selected_row,
                model.persist_enabled,
                model.actions,
                model.summary,
                model.has_history,
            )
        } else {
            (
                Vec::new(),
                -1,
                state_ref.clipboard_persist,
                Vec::new(),
                String::new(),
                !state_ref.clipboard_entries.is_empty(),
            )
        }
    };
    view.set_clipboard_tab(rows, selected_row, persist, actions, &summary, has_history);
}

pub(crate) fn handle_clipboard_tab_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
) {
    match key {
        "clear" => {
            clear_clipboard(view, state);
        }
        "unpin_all" => {
            let save_error = {
                let mut state_ref = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                }
                if state_ref.clipboard_persist {
                    crate::shell::events::clipboard::persist_current_clipboard_store(
                        &state_ref.core,
                    )
                    .err()
                } else {
                    None
                }
            };
            refresh_current_view(view, state);
            match save_error {
                Some(error) => {
                    view.set_status(&format!("已取消固定，但本地历史文件保存失败：{error}"))
                }
                None => view.set_status("已取消全部固定"),
            }
        }
        "toggle_persist" => {
            let next = !state.borrow().clipboard_persist;
            toggle_clipboard_persist_setting(view, state, next);
            let message = if next {
                "已开启持久保存 · 文本记录会跨重启保留"
            } else {
                "已关闭持久保存 · 仅保留在当前会话"
            };
            view.set_status(message);
        }
        _ => {}
    }
}

pub(crate) fn handle_clipboard_tab_preview_requested(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let preview = {
        let state_ref = state.borrow();
        let Some(result) = state_ref.current_results.get(index) else {
            return;
        };
        let Action::CopyClipboardEntry(sequence) = result.action else {
            return;
        };
        crate::kernel::pages::clipboard_preview_for_entry(&state_ref.core, sequence)
    };
    let (blocks, preview_image, has_preview_image) = preview;
    if blocks.is_empty() && !has_preview_image {
        return;
    }
    view.show_clipboard_tab_preview(blocks, preview_image, has_preview_image);
}

pub(crate) fn handle_clipboard_tab_row_secondary(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let outcome = {
        let mut state_ref = state.borrow_mut();
        let Some(result) = state_ref.current_results.get(index) else {
            return;
        };
        let Action::CopyClipboardEntry(sequence) = result.action else {
            return;
        };
        let mut pinned = false;
        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
            if catalog.is_clipboard_pinned(sequence) {
                catalog.unpin_clipboard(sequence);
            } else {
                catalog.pin_clipboard(sequence);
                pinned = true;
            }
        }
        let save_error = if state_ref.clipboard_persist {
            crate::shell::events::clipboard::persist_current_clipboard_store(&state_ref.core).err()
        } else {
            None
        };
        // Reordering (pinned section first) changes row indices; clear the
        // selected key so the refreshed view picks a valid row again.
        state_ref.selected_key = None;
        (pinned, save_error)
    };
    refresh_current_view(view, state);
    match (outcome.0, outcome.1) {
        (_, Some(error)) => {
            view.set_status(&format!("已更新固定状态，但本地历史文件保存失败：{error}"));
        }
        (true, None) => view.set_status("已固定该剪贴板条目"),
        (false, None) => view.set_status("已取消固定该剪贴板条目"),
    }
}

pub(crate) fn open_windows_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !state.borrow().settings.plugins.windows {
        show_action_error(view, "窗口管理插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let (page, effective_selected) = {
        let state_ref = state.borrow();
        windows_page_model(&state_ref, "", None, None)
    };
    state.borrow_mut().active_page = Some(ActivePage::Windows {
        filter: String::new(),
        selected: effective_selected,
        status: String::new(),
    });
    view.set_status(&page.status);
    view.show_page(page);
    let files_handle = view.files_handle();
    let _ = std::thread::Builder::new()
        .name("pipit-window-page-refresh".to_owned())
        .spawn(move || {
            let windows = pipit_platform_windows::list_windows(500)
                .into_iter()
                .map(|window| pipit_ui::WindowHit {
                    hwnd: window.hwnd,
                    title: window.title,
                    process_name: window.process_name,
                })
                .collect::<Vec<_>>();
            files_handle.report_windows(windows);
        });
}

/// 在持有 `AppState` 可变借用期间执行内核动作，并把 `hide` 请求延迟到借用释放之后：
/// `view.hide()` 会同步 emit `SettingsCancelHotkeyRecording`，其处理器会再次借用
/// `AppState`，若此时仍持有可变借用就会 `RefCell` panic。
fn defer_hide_after_borrow<T>(
    state: &std::cell::RefCell<T>,
    run: impl FnOnce(&mut T) -> (bool, bool),
    hide: impl FnOnce(),
) -> bool {
    let (handled, hide_requested) = {
        let mut state_ref = state.borrow_mut();
        run(&mut state_ref)
    };
    if !(handled && hide_requested) {
        return handled;
    }
    hide();
    handled
}

pub(crate) fn execute_action(
    action: Action,
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: u64,
) {
    let handled = defer_hide_after_borrow(
        state,
        |state_ref| {
            let mut effects = crate::shell::host::ShellActionEffects::new(view);
            let handled = kernel::effects::execute_effect_action(
                action.clone(),
                &mut state_ref.core,
                key,
                &mut effects,
            );
            (handled, effects.hide_requested)
        },
        || {
            let _ = view.hide();
        },
    );
    if handled {
        return;
    }
    match action {
        Action::EnableClipboard => enable_clipboard(view, state, false, true),
        Action::EnableClipboardPersistent => enable_clipboard(view, state, true, true),
        Action::DisableClipboard => disable_clipboard(view, state),
        Action::ClearClipboard => clear_clipboard(view, state),
        Action::OpenClipboardPage => {
            record_success(state, key);
            open_clipboard_scope(view, state);
        }
        Action::CopyClipboardEntry(sequence) => copy_clipboard_image_entry(view, state, sequence),
        Action::OpenJsonTool => open_json_page(view, state, key),
        Action::OpenDiffTool => open_diff_page(view, state, key),
        Action::OpenWindowsPage => open_windows_page(view, state, key),
        Action::OpenPluginPage { plugin_id, page_id } => {
            open_plugin_page(view, state, &plugin_id, &page_id, key)
        }
        Action::OpenDynamicDetail {
            plugin_id,
            result_key,
        } => open_dynamic_detail(view, state, &plugin_id, result_key),
        Action::DynamicEnterScope {
            plugin_id,
            scope_id,
        } => execute_dynamic_enter_scope(view, state, &plugin_id, &scope_id),
        Action::DynamicRetryQuery { plugin_id } => {
            execute_dynamic_retry_query(view, state, &plugin_id)
        }
        Action::OpenPluginSettings { plugin_id } => {
            open_plugin_settings_page(view, state, &plugin_id)
        }
        Action::PluginCommand {
            plugin_id,
            command_id,
            argument,
        } => {
            queue_plugin_command(view, state, &plugin_id, &command_id, &argument);
        }
        Action::QuickLinkAdd {
            keyword,
            title,
            url_template,
        } => save_quicklink(
            view,
            state,
            QuickLink {
                keyword,
                title,
                url_template,
            },
        ),
        Action::QuickLinkRemove(keyword) => remove_quicklink(view, state, &keyword),
        Action::FillQuery(prefix) => {
            let token = fill_query_tool_token(&prefix);
            let is_active_hint = state.borrow().active_tool.as_ref().is_some_and(|context| {
                context.prefix == prefix
                    || token
                        .as_ref()
                        .is_some_and(|(token_prefix, _)| context.prefix == *token_prefix)
            });
            if is_active_hint {
                let status = status_for_state(&state.borrow());
                view.set_status(&status);
                view.request_redraw();
                return;
            }
            record_success(state, key);
            if let Some((token_prefix, label)) = token {
                enter_tool_token(view, state, &token_prefix, &label);
            } else {
                apply_plain_query(view, state, &prefix);
                refresh_current_view(view, state);
                view.set_status("已填充查询 · 继续输入或按 Enter 执行");
                view.request_redraw();
            }
        }
        Action::FillSearchQuery(query) => {
            apply_plain_query(view, state, &query);
            refresh_current_view(view, state);
            view.set_status("已填入搜索词 · 按 Enter 执行");
            view.request_redraw();
        }
        Action::DeleteSearchHistory(query) => {
            let removed = state.borrow_mut().search_history.remove(&query);
            refresh_current_view(view, state);
            view.set_status(if removed {
                "已删除这条搜索记录"
            } else {
                "该搜索记录已不存在"
            });
            view.request_redraw();
        }
        Action::PinClipboardEntry(sequence) => {
            let save_error = {
                let mut state_ref = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.pin_clipboard(sequence);
                }
                if state_ref.clipboard_persist {
                    crate::shell::events::clipboard::persist_current_clipboard_store(
                        &state_ref.core,
                    )
                    .err()
                } else {
                    None
                }
            };
            refresh_current_view(view, state);
            match save_error {
                Some(error) => view.set_status(&format!("已固定，但本地密文保存失败：{error}")),
                None => view.set_status("已固定该剪贴板条目"),
            }
        }
        Action::RemoveClipboardEntry(sequence) => {
            {
                let mut state = state.borrow_mut();
                let removed_file = state
                    .clipboard_entries
                    .iter()
                    .find(|entry| entry.sequence == sequence)
                    .and_then(|entry| match &entry.payload {
                        pipit_protocol::view::ClipboardPayload::Image(image) => {
                            Some(image.file.clone())
                        }
                        pipit_protocol::view::ClipboardPayload::Text { .. } => None,
                    });
                state
                    .clipboard_entries
                    .retain(|entry| entry.sequence != sequence);
                if let Some(file) = removed_file {
                    pipit_platform_windows::clipboard_image::remove_staged_file(&file);
                }
                let entries = state.clipboard_entries.clone();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.remove_clipboard_entry(sequence);
                    catalog.set_clipboard_entries(entries);
                }
                if state.clipboard_persist
                    && let Err(e) = crate::shell::events::clipboard::persist_current_clipboard_store(
                        &state.core,
                    )
                {
                    view.set_status(&format!("已从内存移除，本地密文更新失败：{e}"));
                    return;
                }
            }
            refresh_current_view(view, state);
            view.set_status("已删除该剪贴板条目");
        }
        Action::ClearPinnedClipboard => {
            let save_error = {
                let mut state_ref = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                }
                if state_ref.clipboard_persist {
                    crate::shell::events::clipboard::persist_current_clipboard_store(
                        &state_ref.core,
                    )
                    .err()
                } else {
                    None
                }
            };
            refresh_current_view(view, state);
            match save_error {
                Some(error) => view.set_status(&format!("已取消固定，但本地密文保存失败：{error}")),
                None => view.set_status("已取消全部固定"),
            }
        }
        Action::ShowQrCode(text) => match qrcode_view::write_preview(&text) {
            Ok(path) => match pipit_platform_windows::open_path(&path) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法打开二维码预览：{error}")),
            },
            Err(error) => show_action_error(view, format!("无法生成二维码：{error}")),
        },
        Action::OpenSettings => {
            open_settings_window(view, state);
        }
        Action::OpenMonitor => {
            state.borrow_mut().active_page = None;
            if view.is_page_open() {
                view.close_page();
            }
            let snapshot = build_settings_snapshot(&state.borrow());
            if let Err(error) = view.show_settings_tab(snapshot, 4) {
                show_action_error(view, format!("无法打开性能监控：{error}"));
            } else {
                push_perf_snapshot(view, state);
            }
        }
        Action::ShowAbout => {
            if let Err(error) = view.show_about() {
                show_action_error(view, format!("无法打开关于窗口：{error}"));
            }
        }
        _ => {}
    }
}

pub(crate) fn execute_secondary_action(
    action: Action,
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: u64,
) {
    let handled = defer_hide_after_borrow(
        state,
        |state_ref| {
            let mut effects = crate::shell::host::ShellActionEffects::new(view);
            let handled = kernel::effects::execute_secondary_effect_action(
                action.clone(),
                &mut state_ref.core,
                key,
                &mut effects,
            );
            (handled, effects.hide_requested)
        },
        || {
            let _ = view.hide();
        },
    );
    if handled {
        return;
    }
    match action {
        Action::DeleteSearchHistory(query) => {
            let removed = state.borrow_mut().search_history.remove(&query);
            refresh_current_view(view, state);
            view.set_status(if removed {
                "已删除这条搜索记录"
            } else {
                "该搜索记录已不存在"
            });
            view.request_redraw();
        }
        _ => {
            view.set_status("此结果没有辅助动作");
            view.request_redraw();
        }
    }
}

fn clear_staged_clipboard_images() {
    pipit_platform_windows::clipboard_image::clear_staged_images();
}

/// Removes leftover staged images from a previous run on a background thread.
/// Only files older than `cutoff` (captured before this process started) are
/// removed, so the cleanup never races with a fresh capture.
pub(crate) fn spawn_clipboard_image_cleanup() {
    let cutoff = std::time::SystemTime::now();
    let _ = std::thread::Builder::new()
        .name("pipit-clipboard-cleanup".to_owned())
        .spawn(move || {
            pipit_platform_windows::clipboard_image::clear_stale_files(cutoff);
        });
}

fn set_clipboard_action_status(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    message: &str,
) {
    if matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    ) {
        set_page_status(view, state, message);
    } else {
        view.set_status(message);
        view.request_redraw();
    }
}

fn remove_missing_clipboard_image(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    sequence: u64,
) {
    {
        let mut state_ref = state.borrow_mut();
        state_ref
            .clipboard_entries
            .retain(|entry| entry.sequence != sequence);
        let entries = state_ref.clipboard_entries.clone();
        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
            catalog.remove_clipboard_entry(sequence);
            catalog.set_clipboard_entries(entries);
        }
        if state_ref.clipboard_persist {
            let _ =
                crate::shell::events::clipboard::persist_current_clipboard_store(&state_ref.core);
        }
    }
    refresh_current_view(view, state);
    set_clipboard_action_status(view, state, "图片文件已丢失，已移除该条目");
}

/// Pastes a clipboard image entry back to the OS clipboard. The PNG decode and
/// clipboard write run off the UI thread; the next capture with the same
/// dimensions inside the self-write window is suppressed by the clipboard
/// event handler.
pub(crate) fn copy_clipboard_image_entry(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    sequence: u64,
) {
    let payload = {
        let state_ref = state.borrow();
        state_ref
            .clipboard_entries
            .iter()
            .find(|entry| entry.sequence == sequence)
            .map(|entry| entry.payload.clone())
    };
    let Some(payload) = payload else {
        set_clipboard_action_status(view, state, "该剪贴板条目已不存在");
        return;
    };
    let pipit_protocol::view::ClipboardPayload::Image(info) = payload else {
        // Text entries are copied synchronously by the kernel effect path.
        return;
    };
    if !info.file.is_file() {
        remove_missing_clipboard_image(view, state, sequence);
        return;
    }
    crate::shell::events::clipboard::suppress_next_image_capture(info.width, info.height);
    let handle = view.clipboard_handle();
    let file = info.file;
    let spawned = std::thread::Builder::new()
        .name("pipit-clipboard-paste-image".to_owned())
        .spawn(move || {
            let result = pipit_platform_windows::load_clipboard_png_rgba(&file).and_then(
                |(width, height, rgba)| {
                    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
                    clipboard
                        .set_image(arboard::ImageData {
                            width: width as usize,
                            height: height as usize,
                            bytes: std::borrow::Cow::Owned(rgba),
                        })
                        .map_err(|e| e.to_string())
                },
            );
            if result.is_err() {
                crate::shell::events::clipboard::clear_suppressed_image_capture();
            }
            handle.report_image_copied(result.err());
        });
    if spawned.is_err() {
        crate::shell::events::clipboard::clear_suppressed_image_capture();
        set_clipboard_action_status(view, state, "无法启动图片复制线程");
    }
}

pub(crate) fn enable_clipboard(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    persist: bool,
    reset_query: bool,
) {
    if state.borrow().clipboard_watcher.is_some() {
        return;
    }
    let clipboard_handle = view.clipboard_handle();
    match pipit_platform_windows::start_clipboard_watcher(move |event| match event {
        pipit_platform_windows::ClipboardCapture::Text(text) => {
            clipboard_handle.report(text.text);
        }
        pipit_platform_windows::ClipboardCapture::Image(image) => {
            clipboard_handle.report_image(image);
        }
        pipit_platform_windows::ClipboardCapture::Skipped(reason) => {
            clipboard_handle.report_image_skipped(reason);
        }
    }) {
        Ok(watcher) => {
            let status = if persist {
                "剪贴板历史已开启 · 持久保存".to_owned()
            } else {
                "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned()
            };
            let save_error = {
                let mut state = state.borrow_mut();
                state.clipboard_watcher = Some(watcher);
                state.clipboard_persist = persist;
                state.settings.plugins.clipboard = true;
                state.settings.plugins.clipboard_persist = persist;
                let save_error = state.settings.save().err();
                state.status_hint = status.clone();
                if reset_query {
                    state.active_tool = None;
                    state.query.clear();
                }
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_clipboard_enabled(true);
                }
                save_error
            };
            if persist {
                let restored = pipit_platform_windows::load_clipboard_store();
                let (entries, pinned) =
                    crate::shell::events::clipboard::restore_stored_entries(restored);
                let count = entries.len() as u64;
                let mut state = state.borrow_mut();
                state.clipboard_entries = entries;
                state.clipboard_sequence = count;
                let entries = state.clipboard_entries.clone();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_clipboard_entries(entries);
                    catalog.clear_pinned_clipboard();
                    for sequence in pinned {
                        catalog.pin_clipboard(sequence);
                    }
                }
            }
            if reset_query {
                apply_plain_query(view, state, "");
            }
            refresh_current_view(view, state);
            match save_error {
                Some(error) => {
                    show_action_error(view, format!("剪贴板已开启，但设置未能保存：{error}"));
                }
                None => view.set_status(&status),
            }
        }
        Err(error) => show_action_error(view, format!("无法开启剪贴板监听：{error}")),
    }
}

pub(crate) fn disable_clipboard(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let (watcher, close_page, save_error) = {
        let mut state = state.borrow_mut();
        let watcher = state.clipboard_watcher.take();
        state.clipboard_persist = false;
        state.settings.plugins.clipboard = false;
        state.settings.plugins.clipboard_persist = false;
        let save_error = state.settings.save().err();
        state.clipboard_entries.clear();
        state.clipboard_sequence = 0;
        state.status_hint = "剪贴板历史已关闭并清除".to_owned();
        state.active_tool = None;
        state.query.clear();
        let close_page = matches!(state.active_page, Some(ActivePage::Clipboard { .. }));
        if close_page {
            state.active_page = None;
        }
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_clipboard_enabled(false);
            catalog.clear_pinned_clipboard();
        }
        (watcher, close_page, save_error)
    };
    #[cfg(any(windows, target_os = "macos"))]
    drop(watcher);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = watcher;
    let _ = pipit_platform_windows::clear_clipboard_store();
    clear_staged_clipboard_images();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    if close_page {
        view.close_page();
    }
    match save_error {
        Some(error) => {
            show_action_error(view, format!("剪贴板已关闭，但设置未能保存：{error}"));
        }
        None => view.set_status("剪贴板历史已关闭并清空"),
    }
}

pub(crate) fn clear_clipboard(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let page_open = matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    );
    {
        let mut state = state.borrow_mut();
        state.clipboard_entries.clear();
        state.clipboard_sequence = 0;
        state.status_hint = "剪贴板历史已清空".to_owned();
        state.active_tool = None;
        state.query.clear();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.clear_pinned_clipboard();
            catalog.set_clipboard_entries(Vec::new());
        }
        if let Some(ActivePage::Clipboard {
            selected, status, ..
        }) = &mut state.active_page
        {
            *selected = None;
            *status = "剪贴板历史已清空".to_owned();
        }
    }
    let _ = pipit_platform_windows::clear_clipboard_store();
    clear_staged_clipboard_images();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    if page_open {
        refresh_page_dynamic(view, state);
    }
    view.set_status("剪贴板历史已清空");
}

pub(crate) fn reload_installed_plugins(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let mut installed = plugin_packages::load_installed();
    for (id, _name, issues) in plugin_packages::disable_plugins_missing_permissions(&mut installed)
    {
        eprintln!(
            "pipit: plugin {id} disabled for missing permission: {}",
            issues.join("; ")
        );
    }
    let cache = plugin_packages::build_settings_cache(&installed);
    let mut state_ref = state.borrow_mut();
    if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
        catalog.set_installed_plugins_with_cache(installed.clone(), &cache);
    }
    let reg = scopes::ScopeRegistry::build_with_cache(&installed, &state_ref.settings, &cache);
    state_ref.active_scope_id = reg.normalize_scope_id(&state_ref.active_scope_id);
    state_ref.scope_registry = reg;
    let close_dynamic_detail = page_closes_on_plugin_reload(&state_ref.active_page);
    let should_close_page = match &state_ref.active_page {
        Some(ActivePage::PluginList {
            plugin_id, page_id, ..
        })
        | Some(ActivePage::PluginDetail {
            plugin_id, page_id, ..
        }) => plugin_pages::find_page(&installed, plugin_id, page_id).is_none(),
        Some(ActivePage::DynamicDetail { .. }) => true,
        _ => false,
    };
    if should_close_page {
        state_ref.active_page = None;
    }
    state_ref.plugin_runtime.reload(&installed);
    state_ref.plugin_service.unload_all();
    dynamic_query_fields(&mut state_ref).clear_session();
    stop_dynamic_query_timer(&state_ref);
    state_ref.last_theme_key.clear();
    state_ref.installed_plugins = installed;
    state_ref.plugin_settings_cache = cache;
    invalidate_action_panel(Some(view), &mut state_ref);
    drop(state_ref);
    if close_dynamic_detail {
        view.close_page();
    }
}

pub(crate) fn open_plugin_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    page_id: &str,
    key: u64,
) {
    let model = {
        let state_ref = state.borrow();
        let (_, spec) =
            match plugin_pages::find_page(&state_ref.installed_plugins, plugin_id, page_id) {
                Some(pair) => pair,
                None => {
                    drop(state_ref);
                    view.set_status("未找到对应的插件页面或插件已停用");
                    return;
                }
            };
        let is_list = spec.kind == plugin_packages::PluginPageKind::List;
        let Some(built) = plugin_pages::build_plugin_page_model(
            &state_ref.installed_plugins,
            &state_ref.plugin_settings_cache,
            plugin_id,
            page_id,
            "",
            None,
            None,
        ) else {
            drop(state_ref);
            view.set_status("未找到对应的插件页面或插件已停用");
            return;
        };
        (is_list, built)
    };
    let _ = key;
    if key != 0 {
        record_success(state, key);
    }
    let (is_list, (page, effective_selected)) = model;
    state.borrow_mut().active_page = Some(if is_list {
        ActivePage::PluginList {
            plugin_id: plugin_id.to_owned(),
            page_id: page_id.to_owned(),
            filter: String::new(),
            selected: effective_selected,
            status: String::new(),
        }
    } else {
        ActivePage::PluginDetail {
            plugin_id: plugin_id.to_owned(),
            page_id: page_id.to_owned(),
            status: String::new(),
        }
    });
    view.set_status(&page.status);
    view.show_page(page);
}

pub(crate) fn release_idle_caches(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let mut state_ref = state.borrow_mut();
    state_ref.content_cancel.store(true, Ordering::Relaxed);
    state_ref.plugin_service.release_idle_workers();
    invalidate_action_panel(Some(view), &mut state_ref);
    let windows_page_open = matches!(state_ref.active_page, Some(ActivePage::Windows { .. }));
    if session::should_clear_volatile_on_hide(windows_page_open)
        && let SearchBackend::Commands(catalog) = &mut state_ref.backend
    {
        catalog.clear_volatile();
    }
    state_ref.search_history.clear_icon_cache();
    if state_ref.query.trim().is_empty() && state_ref.active_scope_id == "all" {
        state_ref.full_results.clear();
        state_ref.full_results.shrink_to_fit();
        state_ref.full_results_query.clear();
    }
}

/// Converts a fresh platform app scan into UI/file hits used by the catalog.
pub(crate) fn scan_app_hits(limit: usize) -> Vec<pipit_ui::FileHit> {
    pipit_platform_windows::scan_installed_apps(limit)
        .into_iter()
        .enumerate()
        .filter_map(|(index, app)| {
            let parsed = app
                .key
                .strip_prefix("app-")
                .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
            let key = parsed | (1_u64 << 63);
            let path = app.path.to_string_lossy().into_owned();
            Some(pipit_ui::FileHit {
                id: key,
                name: app.name,
                path,
                group: app.group,
                is_directory: false,
                is_app: true,
                icon: (index < if cfg!(target_os = "macos") { 512 } else { 64 })
                    .then(|| icon_from_path(&app.path, key))
                    .flatten(),
            })
        })
        .collect()
}

/// Refreshes the hot app index in the background when it is enabled and stale.
pub(crate) fn schedule_app_refresh_if_needed(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let (should, in_flight) = {
        let mut state_ref = state.borrow_mut();
        let policy = {
            let resolved = state_ref
                .scope_registry
                .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
            catalog_source_policy_for_scope(
                &state_ref.scope_registry,
                &state_ref.settings,
                &resolved.scope_id,
            )
        };
        let enabled = policy.apps;
        let now = Instant::now();
        let should = session::should_refresh_apps(
            enabled,
            state_ref.app_refresh_in_flight.load(Ordering::Relaxed),
            state_ref.last_app_refresh,
            now,
        );
        if should {
            state_ref.last_app_refresh = Some(now);
            state_ref
                .app_refresh_in_flight
                .store(true, Ordering::Relaxed);
        }
        (should, Arc::clone(&state_ref.app_refresh_in_flight))
    };
    if !should {
        return;
    }
    let files_handle = view.files_handle();
    let in_flight_for_thread = Arc::clone(&in_flight);
    if let Err(error) = std::thread::Builder::new()
        .name("pipit-apps-refresh".to_owned())
        .spawn(move || {
            let apps = scan_app_hits(2_000);
            files_handle.report(apps);
            in_flight_for_thread.store(false, Ordering::Relaxed);
        })
    {
        in_flight.store(false, Ordering::Relaxed);
        eprintln!("pipit: unable to refresh app snapshot: {error}");
    }
}

/// Refreshes the file/folder name index in the background when files are
/// enabled and the snapshot is stale (or `force` on explicit tab entry). Uses
/// a full replace snapshot so removed or renamed entries disappear.
pub(crate) fn schedule_file_refresh_if_needed(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    force: bool,
) {
    let (should, in_flight) = {
        let mut state_ref = state.borrow_mut();
        let enabled = state_ref.settings.plugins.files;
        let now = Instant::now();
        let in_flight_now = state_ref.file_refresh_in_flight.load(Ordering::Relaxed);
        let should = enabled
            && !in_flight_now
            && (force
                || session::should_refresh_files(
                    enabled,
                    in_flight_now,
                    state_ref.last_file_refresh,
                    now,
                ));
        if should {
            state_ref.last_file_refresh = Some(now);
            state_ref
                .file_refresh_in_flight
                .store(true, Ordering::Relaxed);
        }
        (should, Arc::clone(&state_ref.file_refresh_in_flight))
    };
    if !should {
        return;
    }
    let files_handle = view.files_handle();
    let in_flight_for_thread = Arc::clone(&in_flight);
    if let Err(error) = std::thread::Builder::new()
        .name("pipit-file-refresh".to_owned())
        .spawn(move || {
            let files = file_index::scan_common_files(6_000)
                .into_iter()
                .enumerate()
                .map(|(index, file)| pipit_ui::FileHit {
                    id: file.id,
                    name: file.name,
                    path: file.path.to_string_lossy().into_owned(),
                    group: file.group,
                    is_directory: file.is_directory,
                    is_app: false,
                    icon: (index < 80)
                        .then(|| icon_from_path(&file.path, file.id))
                        .flatten(),
                })
                .collect::<Vec<_>>();
            files_handle.report(files);
            files_handle.report_finished();
            in_flight_for_thread.store(false, Ordering::Relaxed);
        })
    {
        in_flight.store(false, Ordering::Relaxed);
        eprintln!("pipit: unable to refresh file snapshot: {error}");
    }
}

/// Schedules only the lazy sources required by the current resolved scope:
/// files (name index) plus volatile windows/processes. Called on query edits
/// and tab switches; global "全部" defaults skip deep sources entirely.
pub(crate) fn schedule_scope_source_refreshes(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    force_files: bool,
) {
    let policy = {
        let state_ref = state.borrow();
        let resolved = state_ref
            .scope_registry
            .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
        catalog_source_policy_for_scope(
            &state_ref.scope_registry,
            &state_ref.settings,
            &resolved.scope_id,
        )
    };
    if policy.files {
        schedule_file_refresh_if_needed(view, state, force_files);
    }
    schedule_volatile_refresh_if_needed(view, &mut state.borrow_mut());
}

pub(crate) fn schedule_volatile_refresh_if_needed(view: &LauncherWindow, state: &mut AppState) {
    let policy = {
        let resolved = state
            .scope_registry
            .parse_scoped_query(&state.query, &state.active_scope_id);
        catalog_source_policy_for_scope(&state.scope_registry, &state.settings, &resolved.scope_id)
    };
    let (need_windows, need_processes) = match &state.backend {
        SearchBackend::Commands(catalog) => (
            policy.windows && !catalog.has_windows(),
            policy.processes && !catalog.has_processes(),
        ),
        SearchBackend::Demo(_) => (false, false),
    };
    if !need_windows && !need_processes {
        return;
    }
    if state
        .volatile_refresh_in_flight
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let in_flight = Arc::clone(&state.volatile_refresh_in_flight);
    let target_hwnd = pipit_platform_windows::last_foreground_window();
    let files_handle = view.files_handle();
    if let Err(error) = std::thread::Builder::new()
        .name("pipit-volatile-refresh".to_owned())
        .spawn(move || {
            if need_windows {
                let mut windows = pipit_platform_windows::list_windows(500);
                if let Some(position) = windows.iter().position(|window| {
                    if cfg!(target_os = "macos") {
                        window.pid as isize == target_hwnd
                    } else {
                        window.hwnd == target_hwnd
                    }
                }) {
                    let target = windows.remove(position);
                    windows.insert(0, target);
                }
                let windows = windows
                    .into_iter()
                    .map(|window| pipit_ui::WindowHit {
                        hwnd: window.hwnd,
                        title: window.title,
                        process_name: window.process_name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_windows(windows);
            }
            if need_processes {
                let processes = pipit_processes::list(300)
                    .into_iter()
                    .map(|process| pipit_ui::ProcessHit {
                        pid: process.pid,
                        name: process.name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_processes(processes);
            }
            in_flight.store(false, Ordering::Relaxed);
        })
    {
        state
            .volatile_refresh_in_flight
            .store(false, Ordering::Relaxed);
        eprintln!("pipit: unable to refresh volatile snapshots: {error}");
    }
}

/// K2-A: content scans belong to the query text, never to the active scope.
/// The backend needle is derived from the raw query with the same unscoped
/// parse the 全部 view uses, so every tab sees the same content hits.
pub(crate) fn content_scan_needle(
    state: &crate::kernel::state::KernelState,
    query: &str,
) -> Option<String> {
    if state.active_tool.is_some() || !state.settings.plugins.files {
        return None;
    }
    if content_search::parse_content_query(query).is_some() {
        return None;
    }
    let resolved = state
        .scope_registry
        .parse_scoped_query(query, &state.active_scope_id);
    if !scope_allows_implicit_content_scan(
        &state.scope_registry,
        &state.settings,
        &resolved.scope_id,
    ) {
        return None;
    }
    let trimmed = resolved.effective_query.trim();
    (trimmed.chars().count() >= 2).then(|| trimmed.to_owned())
}

pub(crate) fn cancel_pending_content_scan(state: &mut AppState) {
    state.content_scan_pending = None;
    if let Some(timer) = &state.content_scan_timer {
        timer.stop();
    }
}

/// Query-level content scan with debounce (K2-A): called only when the query
/// text changes. Tab switches (select / cycle / Esc) never cancel, restart or
/// clear a scan.
pub(crate) fn schedule_content_scan_for_query(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
) {
    let files_handle = view.files_handle();
    let weak_state = Rc::downgrade(state);
    let Some((needle, next_gen, cancel_flag)) = ({
        let mut state_ref = state.borrow_mut();
        state_ref.content_cancel.store(true, Ordering::Relaxed);
        let needle = content_scan_needle(&state_ref, &state_ref.query.clone());
        match needle {
            Some(needle) => {
                let next_gen = state_ref.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
                let cancel_flag = Arc::new(AtomicBool::new(false));
                state_ref.content_cancel = Arc::clone(&cancel_flag);
                state_ref.content_scan_pending = Some((next_gen, needle.clone()));
                Some((needle, next_gen, cancel_flag))
            }
            None => {
                cancel_pending_content_scan(&mut state_ref);
                None
            }
        }
    }) else {
        return;
    };
    let mut state_ref = state.borrow_mut();
    let timer = state_ref
        .content_scan_timer
        .get_or_insert_with(Timer::default);
    timer.start(
        TimerMode::SingleShot,
        content_search::QUERY_CONTENT_SCAN_DEBOUNCE,
        move || {
            let Some(state) = weak_state.upgrade() else {
                return;
            };
            let should_spawn =
                {
                    let mut state_ref = state.borrow_mut();
                    let matches_pending = state_ref.content_scan_pending.as_ref().is_some_and(
                        |(generation, pending)| *generation == next_gen && *pending == needle,
                    );
                    if matches_pending {
                        state_ref.content_scan_pending = None;
                    }
                    matches_pending
                };
            if should_spawn {
                spawn_content_search_worker_with_limits(
                    files_handle.clone(),
                    next_gen,
                    Arc::clone(&cancel_flag),
                    needle.clone(),
                    content_search::QUERY_CONTENT_SEARCH_LIMITS,
                );
            }
        },
    );
}

pub(crate) fn spawn_content_search_worker(
    files_handle: pipit_ui::LauncherFilesHandle,
    next_gen: u64,
    cancel_flag: Arc<AtomicBool>,
    needle: String,
) {
    spawn_content_search_worker_with_limits(
        files_handle,
        next_gen,
        cancel_flag,
        needle,
        content_search::FULL_CONTENT_SEARCH_LIMITS,
    );
}

pub(crate) fn spawn_content_search_worker_with_limits(
    files_handle: pipit_ui::LauncherFilesHandle,
    next_gen: u64,
    cancel_flag: Arc<AtomicBool>,
    needle: String,
    limits: content_search::ContentSearchLimits,
) {
    let _ = std::thread::Builder::new()
        .name("pipit-content-search".to_owned())
        .spawn(move || {
            let hits = content_search::search_content_with_limits(&needle, &cancel_flag, limits)
                .into_iter()
                .map(|m| pipit_ui::ContentHit {
                    id: m.id,
                    name: m.name,
                    path: m.path.to_string_lossy().into_owned(),
                    line_number: m.line_number,
                    snippet: m.snippet,
                })
                .collect();
            if !cancel_flag.load(Ordering::Relaxed) {
                files_handle.report_content_hits(next_gen, hits);
            }
        });
}

pub(crate) fn sync_tray_items(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let items = {
        let s = state.borrow();
        tray_menu::build_tray_quick_items(&s.settings, &s.installed_plugins)
    };
    view.set_tray_quick_items(&items);
}

pub(crate) fn ensure_idle_reap_timer(state: &Rc<RefCell<AppState>>) {
    let need_timer = {
        let s = state.borrow();
        s.idle_reap_timer.is_none()
    };
    if !need_timer {
        return;
    }
    let timer = Timer::default();
    let weak_state = Rc::downgrade(state);
    timer.start(TimerMode::Repeated, Duration::from_secs(30), move || {
        if let Some(state) = weak_state.upgrade() {
            state.borrow().plugin_service.reap_idle();
        }
    });
    state.borrow_mut().idle_reap_timer = Some(timer);
}

pub(crate) fn queue_plugin_command(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    command_id: &str,
    argument: &str,
) {
    let s = state.borrow();
    let Some(plugin) = s
        .installed_plugins
        .iter()
        .find(|p| p.enabled && p.package.id == plugin_id)
        .cloned()
    else {
        drop(s);
        view.set_status("未找到对应插件或插件已停用");
        return;
    };
    s.plugin_service.execute(
        Arc::new(plugin),
        s.plugin_settings_cache.clone(),
        command_id.to_owned(),
        argument.to_owned(),
    );
    drop(s);
    view.set_status("插件正在执行…");
}

pub(crate) fn apply_action_panel_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    delta: isize,
) -> bool {
    let requested_page = {
        let state_ref = state.borrow();
        let Some(panel) = state_ref.action_panel.as_ref() else {
            return false;
        };
        if state_ref.selected_key != Some(panel.result_key) {
            return false;
        }
        let current_target = state_ref
            .current_results
            .iter()
            .find(|result| result.item.id == panel.result_key)
            .and_then(|result| host_context_target_for_state(&state_ref, result));
        if panel.target != current_target {
            return false;
        }
        if delta < 0 {
            panel.page.saturating_sub(1)
        } else {
            panel.page.saturating_add(1)
        }
    };
    let (page_options, plan) = {
        let state_ref = state.borrow();
        let Some(panel) = state_ref.action_panel.as_ref() else {
            return false;
        };
        paginated_action_options(&panel.all_options, requested_page)
    };
    let ui_actions = page_options
        .iter()
        .map(|option| option.ui.clone())
        .collect::<Vec<_>>();
    {
        let mut state_ref = state.borrow_mut();
        let Some(panel) = state_ref.action_panel.as_mut() else {
            return false;
        };
        panel.page = plan.page;
        state_ref.action_options = page_options;
    }
    if view.set_actions(ui_actions) {
        view.set_status("操作 · ↑↓ 选择 · Enter 执行 · Esc 返回");
        view.request_redraw();
        true
    } else {
        false
    }
}

pub(crate) fn execute_context_action(
    snapshot: &ContextActionSnapshot,
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
) {
    let prepared = {
        let state_ref = state.borrow();
        let current_key = state_ref.selected_key;
        let current_target = current_key
            .and_then(|key| {
                state_ref
                    .current_results
                    .iter()
                    .find(|result| result.item.id == key)
            })
            .and_then(|result| host_context_target_for_state(&state_ref, result));
        context_actions::validate_context_action_snapshot(
            snapshot,
            current_key,
            current_target.as_ref(),
            &state_ref.installed_plugins,
            context_actions::current_context_platform(),
        )
        .and_then(|plugin| {
            context_actions::build_context_action_argument(snapshot)
                .map(|argument| (plugin, argument))
        })
    };
    view.close_actions();
    {
        let mut state_ref = state.borrow_mut();
        clear_action_panel(&mut state_ref);
    }
    match prepared {
        Ok((plugin, argument)) => {
            {
                let state_ref = state.borrow();
                state_ref.plugin_service.execute(
                    Arc::new(plugin),
                    state_ref.plugin_settings_cache.clone(),
                    snapshot.command.clone(),
                    argument,
                );
            }
            view.set_status("插件正在执行…");
        }
        Err(_) => {
            view.set_status(CONTEXT_ACTION_STALE_MESSAGE);
        }
    }
    view.request_redraw();
}

pub(crate) fn apply_plugin_action_outcome(
    view: &LauncherWindow,
    res: pipit_protocol::rpc::DynamicActionOutcome,
) {
    if let Some(text) = res.copy_text
        && let Ok(mut cb) = arboard::Clipboard::new()
    {
        let _ = cb.set_text(text);
    }
    if let Some(url) = res.open_url
        && pipit_protocol::plugin::is_safe_http_url(&url)
    {
        let _ = pipit_platform_windows::shell_open(&url);
    }
    if res.notify_title.is_some() || res.notify_body.is_some() {
        let _ = pipit_platform_windows::show_notification(
            res.notify_title.as_deref().unwrap_or("Pipit 插件"),
            res.notify_body.as_deref().unwrap_or(""),
        );
    }
    let status = if res.status.is_empty() {
        "插件命令已执行".to_owned()
    } else {
        res.status
    };
    view.set_status(&status);
}

pub(crate) fn activate_tray_quick_item(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    id: &str,
) {
    view.show_and_focus();
    match id {
        "builtin.clipboard" => {
            let need_enable =
                !cfg!(target_os = "macos") && state.borrow().clipboard_watcher.is_none();
            if need_enable {
                enable_clipboard(view, state, false, true);
            }
            open_clipboard_scope(view, state);
        }
        "builtin.json" => open_json_page(view, state, 0),
        "builtin.diff" => open_diff_page(view, state, 0),
        "builtin.windows" => open_windows_page(view, state, 0),
        "builtin.settings" => {
            view.set_query_with_cursor("settings ", "settings ".len());
            crate::handle_ui_event(
                &view.downgrade(),
                state,
                UiEvent::QueryEdited {
                    text: "settings ".to_owned(),
                    at: Instant::now(),
                },
            );
        }
        other if other.starts_with("plugin:") => {
            let rest = &other["plugin:".len()..];
            let Some((plugin_id, tray_id)) = rest.split_once(':') else {
                return;
            };
            let action = {
                let s = state.borrow();
                let Some(plugin) = s
                    .installed_plugins
                    .iter()
                    .find(|p| p.enabled && p.package.id == plugin_id)
                else {
                    return;
                };
                let Some(spec) = plugin.package.tray_items.iter().find(|t| t.id == tray_id) else {
                    return;
                };
                let settings_map = s
                    .plugin_settings_cache
                    .get(plugin_id)
                    .cloned()
                    .unwrap_or_default();
                match &spec.action {
                    pipit_protocol::plugin::PluginActionSpec::OpenUrl(tpl) => {
                        Action::OpenUri(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            true,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::CopyText(tpl) => {
                        Action::CopyText(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            false,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::FillQuery(tpl) => {
                        Action::FillQuery(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            false,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::OpenPage(page_id) => {
                        Action::OpenPluginPage {
                            plugin_id: plugin_id.to_owned(),
                            page_id: page_id.clone(),
                        }
                    }
                    pipit_protocol::plugin::PluginActionSpec::Notify(text) => Action::Notify {
                        title: spec.title.clone(),
                        body: pipit_protocol::plugin::expand_plugin_template(
                            text,
                            "",
                            &settings_map,
                            false,
                        ),
                    },
                    pipit_protocol::plugin::PluginActionSpec::PluginCommand(cmd) => {
                        Action::PluginCommand {
                            plugin_id: plugin_id.to_owned(),
                            command_id: cmd.clone(),
                            argument: String::new(),
                        }
                    }
                }
            };
            execute_action(action, view, state, 0);
        }
        _ => {}
    }
}

pub(crate) fn apply_current_theme(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let sys_light = pipit_platform_windows::system_uses_light_theme();
    let palette = {
        let mut state_ref = state.borrow_mut();
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            state_ref.settings.color_mode.as_str(),
            state_ref.settings.liquid_glass,
            state_ref.settings.frosted,
            state_ref.settings.shadow,
            state_ref.settings.active_theme,
            sys_light
        );
        if state_ref.last_theme_key == key {
            return;
        }
        state_ref.last_theme_key = key;
        theme::resolve_theme(
            state_ref.settings.color_mode,
            state_ref.settings.liquid_glass,
            state_ref.settings.frosted,
            state_ref.settings.shadow,
            &state_ref.settings.active_theme,
            &state_ref.installed_plugins,
            sys_light,
        )
    };
    view.apply_theme(&palette);
}

pub(crate) fn push_perf_snapshot(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let snapshot = {
        let mut state_ref = state.borrow_mut();
        let counts = match &state_ref.backend {
            SearchBackend::Commands(catalog) => catalog.inventory_counts(),
            SearchBackend::Demo(items) => (items.len(), 0, 0, 0, 0, 0),
        };
        state_ref.perf.capture_snapshot(counts)
    };
    view.update_perf_monitor(snapshot);
}

pub(crate) fn cycle_visible_scope(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    primary_only: bool,
    delta: i32,
) {
    if delta == 0 {
        return;
    }
    dismiss_active_tool(view, state);
    let next_scope = cycle_scope_target(&state.borrow(), primary_only, delta);
    let clear_keyword = {
        let mut state_ref = state.borrow_mut();
        state_ref.active_scope_id = next_scope.clone();
        // K7″: cycling onto 剪贴板 with only a clipboard keyword in the box
        // clears it, so the keyword never turns into a filter term.
        let clear = cycle_clears_clipboard_keyword(&next_scope, &state_ref.query);
        if clear {
            state_ref.query.clear();
        }
        clear
    };
    if clear_keyword {
        view.set_query("");
    }
    refresh_current_view_cached(view, state, true);
    schedule_scope_source_refreshes(view, state, true);
    schedule_content_scan_for_query(view, state);
}

/// K7″: cycling onto the 剪贴板 scope while the query is exactly a clipboard
/// keyword clears the query (see `plan_scope_selection` for the select path).
fn cycle_clears_clipboard_keyword(next_scope: &str, query: &str) -> bool {
    next_scope == "clipboard" && pipit_kernel::commands::is_clipboard_keyword(query)
}

/// K4′ ring target: primary moves (Tab/Shift+Tab/Alt+←→) walk only the
/// visible primary ring; sub-ring moves (ui cycle-scope) walk only the visible
/// sub ring and are a no-op when it is empty or single-entry — they never
/// fall back to switching a primary tab.
fn cycle_scope_target(
    state: &crate::kernel::state::KernelState,
    primary_only: bool,
    delta: i32,
) -> String {
    let visible_ids = if primary_only {
        &state.visible_primary_scope_ids
    } else {
        &state.visible_sub_scope_ids
    };
    state
        .scope_registry
        .cycle_visible_scope(visible_ids, &state.active_scope_id, delta as isize)
}

pub(crate) fn select_scope(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, scope_key: &str) {
    dismiss_active_tool(view, state);
    let plan = {
        let state_ref = state.borrow();
        plan_scope_selection(
            &state_ref.scope_registry,
            &state_ref.active_scope_id,
            &state_ref.query,
            scope_key,
        )
    };
    {
        let mut state_ref = state.borrow_mut();
        if plan.replaced_query {
            state_ref.query = plan.updated_query.clone();
        }
        state_ref.active_scope_id = plan.target_scope_id.clone();
    }
    if plan.replaced_query {
        view.set_query(&plan.needle);
    } else {
        view.focus_search();
    }
    refresh_current_view_cached(view, state, true);
    if plan.target_scope_id == "apps" || plan.target_scope_id == "all" {
        schedule_app_refresh_if_needed(view, state);
    }
    schedule_scope_source_refreshes(view, state, true);
    schedule_content_scan_for_query(view, state);
}

pub(crate) fn refresh_current_view(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    refresh_current_view_cached(view, state, false);
}

pub(crate) fn refresh_current_view_cached(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    reuse_cached_base: bool,
) {
    refresh_current_view_with_mode(view, state, reuse_cached_base, DynamicQueryMode::Immediate);
}

/// Refresh triggered by background catalog batches (files, windows,
/// processes). Keeps the same debounce semantics as keyboard edits so a
/// background refresh cannot submit pending inline/dynamic plugin queries
/// immediately; the shell arms the one-shot debounce timer afterwards.
pub(crate) fn refresh_current_view_debounced(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let state_owner = Rc::clone(state);
    refresh_current_view_with_mode(view, state, false, DynamicQueryMode::Debounced);
    let mut state_ref = state_owner.borrow_mut();
    arm_dynamic_query_debounce(&mut state_ref, &state_owner);
}

fn resolved_query_for_state(
    state: &crate::kernel::state::KernelState,
    query: &str,
) -> scopes::ResolvedQuery {
    if state.active_tool.is_some() {
        scopes::ResolvedQuery {
            scope_id: "all".to_owned(),
            effective_query: query.to_owned(),
            inline_triggered: false,
        }
    } else {
        state
            .scope_registry
            .parse_scoped_query(query, &state.active_scope_id)
    }
}

pub(crate) fn refresh_current_view_with_mode(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    reuse_cached_base: bool,
    dynamic_query_mode: DynamicQueryMode,
) {
    let (
        rows,
        selected,
        hint,
        primary_chips,
        sub_chips,
        active_id,
        active_label,
        scope_placeholder,
    ) = {
        let mut state = state.borrow_mut();
        invalidate_action_panel(Some(view), &mut state);
        let query = state.query.clone();
        let resolved = resolved_query_for_state(&state, &query);
        let show_home = query.trim().is_empty() && state.active_scope_id == "all";
        let (rows, results, primary_chips, sub_chips, active_label, scope_placeholder) =
            compute_scoped_view(
                &mut state,
                &query,
                &resolved,
                show_home,
                reuse_cached_base,
                dynamic_query_mode,
            );
        stop_stale_dynamic_query_timer(&state);
        let selected = if query.trim().is_empty() {
            default_selection_for_rows(&rows, &state.source_hints)
        } else {
            state
                .selected_key
                .filter(|id| rows.iter().any(|row| !row.is_header && row.id == *id))
                .or_else(|| default_selection_for_rows(&rows, &state.source_hints))
        };
        state.selected_key = selected;
        state.current_results = results;
        let active_id = state.active_scope_id.clone();
        (
            rows,
            selected,
            status_for_state(&state),
            primary_chips,
            sub_chips,
            active_id,
            active_label,
            scope_placeholder,
        )
    };
    view.set_scope_state(
        &active_id,
        &active_label,
        &scope_placeholder,
        primary_chips,
        sub_chips,
    );
    view.set_rows(rows, selected);
    view.set_status(&hint);
    sync_clipboard_tab(view, state);
    view.request_redraw();
}

pub(crate) fn open_settings_window(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    state.borrow_mut().active_page = None;
    if view.is_page_open() {
        view.close_page();
    }
    let snapshot = build_settings_snapshot(&state.borrow());
    if let Err(error) = view.show_settings(snapshot) {
        show_action_error(view, format!("无法打开设置窗口：{error}"));
    }
}

pub(crate) fn run_plugin_cli(subcmd: PluginSubcommand) -> Result<(), String> {
    let bundled_dir = pipit_platform_windows::bundled_plugin_packages_dir();
    let installed_dir = plugin_packages::installed_plugins_dir()
        .ok_or_else(|| "找不到 Pipit 插件目录".to_owned())?;
    let worker_dir = plugin_packages::plugin_worker_dir()
        .ok_or_else(|| "找不到 Pipit 插件 worker 目录".to_owned())?;
    let data_dir = pipit_platform_windows::paths::current().map(|paths| paths.plugin_data_dir());
    let settings = AppSettings::load();
    run_plugin_cli_with_paths_and_settings(
        subcmd,
        bundled_dir.as_deref(),
        &installed_dir,
        &worker_dir,
        data_dir.as_deref(),
        Some(&settings),
    )
}

/// Shell adapter: borrows kernel state for frecency/history recording.
pub(crate) fn record_success(state: &Rc<RefCell<AppState>>, key: u64) {
    kernel::history::record_successful_action(&mut state.borrow_mut().core, key);
}

pub(crate) type AppSettingsView<'a> = std::cell::Ref<'a, AppState>;

/// Shell adapter: gathers host facts and delegates snapshot building to the
/// kernel. Kept under the historical name so call sites stay unchanged.
pub(crate) fn build_settings_snapshot(state: &AppSettingsView<'_>) -> SettingsSnapshot {
    let host = kernel::settings::SettingsHostFacts {
        clipboard_enabled: state.clipboard_watcher.is_some(),
        auto_start_enabled: pipit_platform_windows::is_auto_start_enabled(),
        hotkey_registered: state.hotkey_guard.is_some(),
        hotkey_recording: state.hotkey_capture.is_some(),
        update: state.update_phase.ui_snapshot(),
    };
    kernel::settings::build_settings_snapshot_for(&state.core, &host)
}

pub(crate) fn save_settings_with_feedback(
    view: &LauncherWindow,
    settings: &AppSettings,
    ok_message: &str,
) {
    match settings.save() {
        Ok(()) => view.set_settings_feedback(ok_message, false),
        Err(error) => view.set_settings_feedback(&error, true),
    }
}

pub(crate) fn persist_hotkey_migration(state: &Rc<RefCell<AppState>>) {
    let candidate = {
        let state_ref = state.borrow();
        if !state_ref.settings.hotkey_needs_migration() {
            return;
        }
        let mut candidate = state_ref.settings.clone();
        candidate.mark_hotkey_migrated();
        candidate
    };
    match candidate.save() {
        Ok(()) => state.borrow_mut().settings = candidate,
        Err(error) => eprintln!("pipit: unable to persist migrated hotkey: {error}"),
    }
}

pub(crate) fn cancel_hotkey_recording(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let had_capture = release_hotkey_capture(&mut state.borrow_mut().hotkey_capture);
    if had_capture {
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

pub(crate) fn handle_hotkey_capture_event(
    weak_view: &LauncherHandle,
    weak_state: &std::rc::Weak<RefCell<AppState>>,
    event: HotkeyCaptureEvent,
) {
    let (Some(view), Some(state)) = (weak_view.upgrade(), weak_state.upgrade()) else {
        return;
    };
    let capture = state.borrow_mut().hotkey_capture.take();
    drop(capture);
    match event {
        HotkeyCaptureEvent::Captured(spec) => apply_hotkey_spec(&view, &state, spec),
        HotkeyCaptureEvent::Cancelled => {
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn start_hotkey_recording(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    if state.borrow().hotkey_capture.is_some() {
        return;
    }
    let weak_view = view.downgrade();
    let weak_state = Rc::downgrade(state);
    match start_hotkey_capture(move |event| {
        handle_hotkey_capture_event(&weak_view, &weak_state, event);
    }) {
        Ok(capture) => {
            state.borrow_mut().hotkey_capture = Some(capture);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
        Err(error) => {
            view.set_settings_feedback(&format!("无法开始录制快捷键：{error}"), true);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn apply_hotkey_setting(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    spec_text: &str,
) {
    let new_spec = match HotkeySpec::parse(crate::settings::current_hotkey_platform(), spec_text) {
        Ok(spec) if spec.is_valid() => spec,
        Ok(_) => {
            view.set_settings_feedback(
                &format!("快捷键至少需要一个修饰键（{}）", hotkey_modifier_hint()),
                true,
            );
            return;
        }
        Err(error) => {
            view.set_settings_feedback(&hotkey_parse_feedback(&error), true);
            return;
        }
    };
    apply_hotkey_spec(view, state, new_spec);
}

pub(crate) fn apply_hotkey_spec(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    new_spec: HotkeySpec,
) {
    if new_spec.platform() != crate::settings::current_hotkey_platform() {
        view.set_settings_feedback("快捷键平台与当前系统不匹配", true);
        return;
    }
    let platform = HotkeyPlatform::current();
    let requested_label = hotkey_label_for(platform, new_spec);
    let (current_spec, current_guard, activation) = {
        let mut state_ref = state.borrow_mut();
        (
            state_ref.settings.hotkey,
            state_ref.hotkey_guard.take(),
            state_ref.activation_handle.clone(),
        )
    };
    let result = transactional_rebind_hotkey(
        current_spec,
        current_guard,
        |guard| guard.spec(),
        new_spec,
        |spec| {
            let activation = activation.clone();
            pipit_platform_windows::register_spec(spec, move || activation.toggle())
        },
        |spec| {
            let mut updated = state.borrow().settings.clone();
            updated.set_hotkey(spec);
            updated.save()
        },
    );
    match result {
        Ok(success) => {
            let HotkeyRebindSuccess {
                spec,
                guard,
                changed,
            } = success;
            let label = hotkey_label_for(platform, spec);
            let status = format!("{label} 唤起 · Esc 隐藏");
            {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.set_hotkey(spec);
                state_ref.hotkey_guard = Some(guard);
                state_ref.hotkey_warning = None;
                state_ref.status_hint = status.clone();
            }
            view.set_status(&status);
            let message = if changed {
                format!("热键已更新为 {label}")
            } else {
                format!("热键已是 {label}")
            };
            view.set_settings_feedback(&message, false);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
        Err(failure) => {
            let HotkeyRebindFailure {
                spec: active_spec,
                guard: active_guard,
                error,
            } = failure;
            let active_label = hotkey_label_for(platform, active_spec);
            let message = match error {
                HotkeyRebindError::Register(error) => {
                    crate::crash_log::log_event(
                        "hotkey.register_failed",
                        &format!("code={}", crate::crash_log::hotkey_error_code(&error)),
                    );
                    error.user_message(platform, &requested_label)
                }
                HotkeyRebindError::Save(error) => {
                    format!("无法保存热键设置：{error}；已保留原热键 {active_label}")
                }
            };
            {
                let mut state_ref = state.borrow_mut();
                state_ref.hotkey_guard = active_guard;
                state_ref.settings.hotkey = active_spec;
                state_ref.hotkey_warning = Some(message.clone());
            }
            view.set_settings_feedback(&message, true);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

pub(crate) fn toggle_plugin_setting(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    id: &str,
    enabled: bool,
) {
    let Some(plugin_id) = BuiltinPluginId::parse(id) else {
        view.set_settings_feedback("未知插件标识", true);
        return;
    };
    if plugin_id == BuiltinPluginId::Clipboard {
        if enabled {
            let persist = state.borrow().settings.plugins.clipboard_persist;
            enable_clipboard(view, state, persist, false);
            if state.borrow().clipboard_watcher.is_some() {
                view.set_settings_feedback("已开启剪贴板历史", false);
            } else {
                view.set_settings_feedback("未能开启剪贴板历史，请检查粘贴板访问权限", true);
            }
        } else {
            disable_clipboard(view, state);
            view.set_settings_feedback("已关闭并清空剪贴板历史", false);
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
        return;
    }
    let (close_page, reload_files, reload_apps) = {
        let mut state_ref = state.borrow_mut();
        state_ref.settings.plugins.set_enabled(plugin_id, enabled);
        let mut reload_files = false;
        let mut reload_apps = false;
        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
            match plugin_id {
                BuiltinPluginId::Windows if !enabled => catalog.clear_windows(),
                BuiltinPluginId::Processes if !enabled => catalog.clear_processes(),
                BuiltinPluginId::Files => {
                    if enabled {
                        reload_files = true;
                    } else {
                        catalog.clear_files();
                    }
                }
                BuiltinPluginId::Apps => {
                    if enabled {
                        reload_apps = true;
                    } else {
                        catalog.clear_apps();
                    }
                }
                _ => {}
            }
        }
        let active_plugin_page = match plugin_id {
            BuiltinPluginId::Transforms => matches!(
                state_ref.active_page,
                Some(ActivePage::Json { .. } | ActivePage::Diff { .. })
            ),
            BuiltinPluginId::Windows => {
                matches!(state_ref.active_page, Some(ActivePage::Windows { .. }))
            }
            _ => false,
        };
        let close_page = !enabled && active_plugin_page;
        if close_page {
            state_ref.active_page = None;
        }
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "插件已启用"
            } else {
                "插件已停用"
            },
        );
        (close_page, reload_files, reload_apps)
    };
    if close_page {
        view.close_page();
    }
    sync_tray_items(view, state);
    if reload_files {
        start_file_index_refresh(view);
    }
    if reload_apps {
        let files_handle = view.files_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-apps-reload".to_owned())
            .spawn(move || {
                let apps = pipit_platform_windows::scan_installed_apps(2_000)
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, app)| {
                        let parsed = app
                            .key
                            .strip_prefix("app-")
                            .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
                        let key = parsed | (1_u64 << 63);
                        Some(pipit_ui::FileHit {
                            id: key,
                            name: app.name,
                            path: app.path.to_string_lossy().into_owned(),
                            group: app.group,
                            is_directory: false,
                            is_app: true,
                            icon: (index < if cfg!(target_os = "macos") { 512 } else { 64 })
                                .then(|| icon_from_path(&app.path, key))
                                .flatten(),
                        })
                    })
                    .collect::<Vec<_>>();
                files_handle.report(apps);
                files_handle.report_finished();
            });
    }
    refresh_current_view(view, state);
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

pub(crate) fn toggle_clipboard_persist_setting(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    {
        let mut state_ref = state.borrow_mut();

        if enabled {
            if state_ref.clipboard_watcher.is_some()
                && let Err(e) = crate::shell::events::clipboard::persist_current_clipboard_store(
                    &state_ref.core,
                )
            {
                view.set_settings_feedback(&format!("未开启持久保存：{e}"), true);
                drop(state_ref);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                return;
            }
            if state_ref.clipboard_watcher.is_some() {
                state_ref.status_hint = "剪贴板历史已开启 · 持久保存".to_owned();
            }
        } else {
            if let Err(e) = pipit_platform_windows::clear_clipboard_store() {
                view.set_settings_feedback(&format!("无法删除密文：{e}"), true);
                drop(state_ref);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                return;
            }
            if state_ref.clipboard_watcher.is_some() {
                state_ref.status_hint = "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned();
            }
        }
        state_ref.clipboard_persist = enabled;
        state_ref.settings.plugins.clipboard_persist = enabled;
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "已开启持久保存"
            } else {
                "已关闭持久保存并删除本地历史文件"
            },
        );
    }
    refresh_current_view(view, state);
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

pub(crate) fn start_file_index_refresh(view: &LauncherWindow) -> bool {
    let files_handle = view.files_handle();
    std::thread::Builder::new()
        .name("pipit-file-refresh".to_owned())
        .spawn(move || {
            let files = file_index::scan_common_files(6_000)
                .into_iter()
                .enumerate()
                .map(|(index, file)| pipit_ui::FileHit {
                    id: file.id,
                    name: file.name,
                    path: file.path.to_string_lossy().into_owned(),
                    group: file.group,
                    is_directory: file.is_directory,
                    is_app: false,
                    icon: (index < 80)
                        .then(|| icon_from_path(&file.path, file.id))
                        .flatten(),
                })
                .collect::<Vec<_>>();
            files_handle.report(files);
            files_handle.report_finished();
        })
        .is_ok()
}

pub(crate) fn save_quicklink(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    link: QuickLink,
) {
    let result = {
        let mut state = state.borrow_mut();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.save_quicklink(link)
        } else {
            Ok(())
        }
    };
    match result {
        Ok(()) => {
            apply_plain_query(view, state, "");
            refresh_current_view(view, state);
            view.set_status("快捷链接已保存");
        }
        Err(error) => show_action_error(view, error),
    }
}

pub(crate) fn remove_quicklink(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    keyword: &str,
) {
    let result = {
        let mut state = state.borrow_mut();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.delete_quicklink(keyword)
        } else {
            Ok(false)
        }
    };
    match result {
        Ok(true) => {
            apply_plain_query(view, state, "");
            refresh_current_view(view, state);
            view.set_status("快捷链接已删除");
        }
        Ok(false) => show_action_error(view, "未找到要删除的快捷链接".to_owned()),
        Err(error) => show_action_error(view, error),
    }
}

pub(crate) fn missing_shortcut_target(path: &Path, shortcut_exists: bool, error: &str) -> bool {
    if !shortcut_exists {
        return false;
    }
    let is_shortcut = path.extension().is_some_and(|extension| {
        matches!(
            extension.to_string_lossy().to_ascii_lowercase().as_str(),
            "lnk" | "url"
        )
    });
    if !is_shortcut {
        return false;
    }
    let lower = error.to_ascii_lowercase();
    lower.contains("path does not exist")
        || lower.contains("shortcut target does not exist")
        || lower.contains("(code 2)")
        || lower.contains("(code 3)")
        || pipit_platform_windows::shortcut_target_missing(path)
}

pub(crate) fn handle_open_path_failure(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    path_text: &str,
    error: &str,
) {
    let path = Path::new(path_text);
    let shortcut_exists = path.is_file();
    let display_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_text.to_owned());
    if missing_shortcut_target(path, shortcut_exists, error) {
        let message = format!(
            "快捷方式「{display_name}」指向的目标已不存在或已被移动，无法打开。\n\n是否只把快捷方式本身移到回收站？\n不会删除目标文件、应用或其他快捷方式。"
        );
        if pipit_platform_windows::confirm("Pipit", &message) {
            match pipit_platform_windows::move_to_recycle_bin(path) {
                Ok(()) => {
                    {
                        let mut state_ref = state.borrow_mut();
                        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                            catalog.remove_app_path(path);
                        }
                    }
                    refresh_current_view(view, state);
                    let _ = view.show();
                    view.set_status(&format!("已将失效快捷方式「{display_name}」移到回收站"));
                    view.request_redraw();
                }
                Err(remove_error) => {
                    let _ = view.show();
                    view.set_status(&format!("无法移除失效快捷方式：{remove_error}"));
                    view.request_redraw();
                }
            }
        } else {
            let _ = view.show();
            view.set_status("快捷方式指向的目标已不存在，未做任何删除");
            view.request_redraw();
        }
        return;
    }
    let _ = view.show();
    view.set_status(&format!("无法打开「{display_name}」：{error}"));
    view.request_redraw();
}

pub(crate) fn show_action_error(view: &LauncherWindow, message: String) {
    view.set_status(&message);
    view.request_redraw();
}

pub(crate) fn icon_from_path(path: &std::path::Path, key: u64) -> Option<pipit_ui::IconImage> {
    pipit_platform_windows::load_or_extract_icon_raster(path, key)
        .ok()
        .filter(|icon| icon.width > 0 && icon.height > 0)
        .map(|icon| pipit_ui::IconImage {
            width: icon.width,
            height: icon.height,
            rgba: Arc::from(icon.rgba),
        })
}

pub(crate) fn open_plugin_settings_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
) {
    let allowed = {
        let state_ref = state.borrow();
        let current = current_dynamic_plugin_id(&state_ref);
        plugin_settings_route_allowed(current.as_deref(), &state_ref.installed_plugins, plugin_id)
    };
    if !allowed {
        view.set_status("只能打开当前插件的设置");
        view.request_redraw();
        return;
    }
    state.borrow_mut().active_page = None;
    if view.is_page_open() {
        view.close_page();
    }
    let snapshot = build_settings_snapshot(&state.borrow());
    if let Err(error) = view.show_settings_plugin(snapshot, plugin_id) {
        show_action_error(view, format!("无法打开插件设置：{error}"));
    }
}

#[cfg(test)]
#[path = "tests/adapters.rs"]
mod tests;
