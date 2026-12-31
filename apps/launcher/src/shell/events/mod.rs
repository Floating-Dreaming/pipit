//! UI event dispatch: routes each `UiEvent` to its per-domain shell handler.

pub(crate) mod clipboard;
pub(crate) mod hotkeys;
pub(crate) mod pages;
pub(crate) mod plugins;
pub(crate) mod prelude;
pub(crate) mod query;
pub(crate) mod settings;
pub(crate) mod update;
pub(crate) mod window;

use crate::AppState;
use pipit_ui::{LauncherHandle, UiEvent};
use std::{cell::RefCell, rc::Rc};

/// Route a UI event to its domain handler. Arm order matches the original match.
pub(crate) fn handle_ui_event(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    event: UiEvent,
) {
    match event {
        UiEvent::QueryEdited { text, at } => query::on_query_edited(weak_view, state, text, at),
        UiEvent::RowSelected(key) => query::on_row_selected(weak_view, state, key),
        UiEvent::RowActivated(key) => query::on_row_activated(weak_view, state, key),
        UiEvent::RowClicked(key) => query::on_row_clicked(weak_view, state, key),
        UiEvent::PageAction { key } => pages::on_page_action(weak_view, state, key),
        UiEvent::PageFilterEdited(text) => pages::on_page_filter_edited(weak_view, state, text),
        UiEvent::PageRowSelected(index) => pages::on_page_row_selected(weak_view, state, index),
        UiEvent::PageRowActivated(index) => pages::on_page_row_activated(weak_view, state, index),
        UiEvent::PageRowSecondaryActivated(index) => {
            pages::on_page_row_secondary_activated(weak_view, state, index)
        }
        UiEvent::PageMoveSelection(delta) => pages::on_page_move_selection(weak_view, state, delta),
        UiEvent::PageDetailScroll { direction, page } => {
            pages::on_page_detail_scroll(weak_view, state, direction, page)
        }
        UiEvent::PageBlockCopy(index) => pages::on_page_block_copy(weak_view, state, index),
        UiEvent::PageClosed => pages::on_page_closed(state),
        UiEvent::ClipboardTabAction(key) => {
            clipboard::on_clipboard_tab_action(weak_view, state, key)
        }
        UiEvent::ClipboardTabPreviewRequested(index) => {
            clipboard::on_clipboard_tab_preview_requested(weak_view, state, index)
        }
        UiEvent::ClipboardTabRowSecondary(index) => {
            clipboard::on_clipboard_tab_row_secondary(weak_view, state, index)
        }
        UiEvent::ScopeSelected(scope_key) => query::on_scope_selected(weak_view, state, scope_key),
        UiEvent::CycleScope(delta) => query::on_cycle_scope(weak_view, state, delta),
        UiEvent::CyclePrimaryScope(delta) => query::on_cycle_primary_scope(weak_view, state, delta),
        UiEvent::ToolTokenDismissed => query::on_tool_token_dismissed(weak_view, state),
        UiEvent::EscapePressed => query::on_escape_pressed(weak_view, state),
        UiEvent::RowSecondaryActivated(key) => {
            query::on_row_secondary_activated(weak_view, state, key)
        }
        UiEvent::ActionsRequested => query::on_actions_requested(weak_view, state),
        UiEvent::ActionsDismissed => query::on_actions_dismissed(weak_view, state),
        UiEvent::ActionSelected(_) => {}
        UiEvent::ActionActivated(index) => query::on_action_activated(weak_view, state, index),
        UiEvent::ClipboardCaptured(text) => {
            clipboard::on_clipboard_captured(weak_view, state, text)
        }
        UiEvent::ClipboardImageCaptured(image) => {
            clipboard::on_clipboard_image_captured(weak_view, state, image)
        }
        UiEvent::ClipboardImageSkipped(reason) => {
            clipboard::on_clipboard_image_skipped(weak_view, state, reason)
        }
        UiEvent::ClipboardImageCopied { error } => {
            clipboard::on_clipboard_image_copied(weak_view, state, error)
        }
        UiEvent::FilesReady { files, finished } => {
            query::on_files_ready(weak_view, state, files, finished)
        }
        UiEvent::FilesAppended(files) => query::on_files_appended(weak_view, state, files),
        UiEvent::WindowsReady(windows) => query::on_windows_ready(weak_view, state, windows),
        UiEvent::ProcessesReady(processes) => {
            query::on_processes_ready(weak_view, state, processes)
        }
        UiEvent::ContentHitsReady { generation, hits } => {
            query::on_content_hits_ready(weak_view, state, generation, hits)
        }
        UiEvent::PluginQueryFinished {
            request_id,
            plugin_id,
            scope_id,
            query,
            items,
            error,
        } => pages::on_plugin_query_finished(
            weak_view,
            state,
            pages::PluginQueryFinishedEvent {
                request_id,
                plugin_id,
                scope_id,
                query,
                items,
                error,
            },
        ),
        UiEvent::PluginActionFinished {
            request_id: _,
            plugin_id: _,
            outcome,
            error,
        } => pages::on_plugin_action_finished(weak_view, outcome, error),
        UiEvent::LauncherHidden => window::on_launcher_hidden(weak_view, state),
        UiEvent::LauncherShown => window::on_launcher_shown(weak_view, state),
        UiEvent::SettingsRequested => settings::on_settings_requested(weak_view, state),
        UiEvent::SettingsToggleSuggestion { key, enabled } => {
            settings::on_settings_toggle_suggestion(weak_view, state, key, enabled)
        }
        UiEvent::SettingsSetSuggestionLimit(limit) => {
            settings::on_settings_set_suggestion_limit(weak_view, state, limit)
        }
        UiEvent::SettingsSetResultLimit(limit) => {
            settings::on_settings_set_result_limit(weak_view, state, limit)
        }
        UiEvent::SettingsSetSectionLimit(limit) => {
            settings::on_settings_set_section_limit(weak_view, state, limit)
        }
        UiEvent::SettingsSetScopeTabsMinResults(limit) => {
            settings::on_settings_set_scope_tabs_min_results(weak_view, state, limit)
        }
        UiEvent::SettingsToggleBehavior { key, enabled } => {
            settings::on_settings_toggle_behavior(weak_view, state, key, enabled)
        }
        UiEvent::SettingsSetDisplayMode(mode) => {
            settings::on_settings_set_display_mode(weak_view, state, mode)
        }
        UiEvent::SettingsSetColorMode(mode) => {
            settings::on_settings_set_color_mode(weak_view, state, mode)
        }
        UiEvent::SettingsToggleLiquidGlass(enabled) => {
            settings::on_settings_toggle_liquid_glass(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleFrosted(enabled) => {
            settings::on_settings_toggle_frosted(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleShadow(enabled) => {
            settings::on_settings_toggle_shadow(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleAutoStart(enabled) => {
            settings::on_settings_toggle_auto_start(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleTrayItem { id, enabled } => {
            settings::on_settings_toggle_tray_item(weak_view, state, id, enabled)
        }
        UiEvent::TrayQuickItemActivated(id) => {
            window::on_tray_quick_item_activated(weak_view, state, id)
        }
        UiEvent::SettingsSelectTheme(theme_id) => {
            settings::on_settings_select_theme(weak_view, state, theme_id)
        }
        UiEvent::SettingsSetLaunchBehavior { target, behavior } => {
            settings::on_settings_set_launch_behavior(weak_view, state, target, behavior)
        }
        UiEvent::SettingsApplyHotkey(spec_text) => {
            hotkeys::on_settings_apply_hotkey(weak_view, state, spec_text)
        }
        UiEvent::SettingsStartHotkeyRecording => {
            hotkeys::on_settings_start_hotkey_recording(weak_view, state)
        }
        UiEvent::SettingsCancelHotkeyRecording => {
            hotkeys::on_settings_cancel_hotkey_recording(weak_view, state)
        }
        UiEvent::SettingsTogglePlugin { id, enabled } => {
            plugins::on_settings_toggle_plugin(weak_view, state, id, enabled)
        }
        UiEvent::SettingsToggleClipboardPersist(enabled) => {
            clipboard::on_settings_toggle_clipboard_persist(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleClipboardPage(enabled) => {
            clipboard::on_settings_toggle_clipboard_page(weak_view, state, enabled)
        }
        UiEvent::SettingsClearClipboard => clipboard::on_settings_clear_clipboard(weak_view, state),
        UiEvent::SettingsToggleWebEngine { key, enabled } => {
            settings::on_settings_toggle_web_engine(weak_view, state, key, enabled)
        }
        UiEvent::SettingsPickPluginPackage => plugins::on_settings_pick_plugin_package(weak_view),
        UiEvent::LauncherShownWithScope(scope_id) => {
            window::on_launcher_shown_with_scope(weak_view, state, scope_id)
        }
        UiEvent::SettingsInstallPluginPackage(path) => {
            plugins::on_settings_install_plugin_package(weak_view, state, path)
        }
        UiEvent::SettingsToggleThirdPartyPlugin { id, enabled } => {
            plugins::on_settings_toggle_third_party_plugin(weak_view, state, id, enabled)
        }
        UiEvent::SettingsUninstallThirdPartyPlugin(id) => {
            plugins::on_settings_uninstall_third_party_plugin(weak_view, state, id)
        }
        UiEvent::SettingsRestoreBundledPlugin { id } => {
            plugins::on_settings_restore_bundled_plugin(weak_view, state, id)
        }
        UiEvent::SettingsSavePluginSetting {
            plugin_id,
            key,
            value,
        } => plugins::on_settings_save_plugin_setting(weak_view, state, plugin_id, key, value),
        UiEvent::SettingsPerfRefresh | UiEvent::PerfMonitorTick => {
            settings::on_settings_perf_refresh(weak_view, state)
        }
        UiEvent::SettingsPerfReset => settings::on_settings_perf_reset(weak_view, state),
        UiEvent::SettingsPerfReleaseIdleCaches => {
            settings::on_settings_perf_release_idle_caches(weak_view, state)
        }
        UiEvent::SettingsAddFolder(path) => {
            settings::on_settings_add_folder(weak_view, state, path)
        }
        UiEvent::SettingsRemoveFolder(path) => {
            settings::on_settings_remove_folder(weak_view, state, path)
        }
        UiEvent::SettingsRefreshFileIndex => settings::on_settings_refresh_file_index(weak_view),
        UiEvent::SettingsToggleScopePinned { id, pinned } => {
            settings::on_settings_toggle_scope_pinned(weak_view, state, id, pinned)
        }
        UiEvent::SettingsToggleHideEmptyTabs(enabled) => {
            settings::on_settings_toggle_hide_empty_tabs(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleDefaultSearchSource { key, enabled } => {
            settings::on_settings_toggle_default_search_source(weak_view, state, key, enabled)
        }
        UiEvent::SettingsToggleSourceHints(enabled) => {
            settings::on_settings_toggle_source_hints(weak_view, state, enabled)
        }
        UiEvent::SettingsToggleUpdateAutoCheck(enabled) => {
            settings::on_settings_toggle_update_auto_check(weak_view, state, enabled)
        }
        UiEvent::SettingsCheckUpdate => update::on_settings_check_update(weak_view, state),
        UiEvent::SettingsInstallUpdate => update::on_settings_install_update(weak_view, state),
        UiEvent::SettingsOpenUpdateDownload => {
            update::on_settings_open_update_download(weak_view, state)
        }
        UiEvent::SettingsRestartToUpdate => update::on_settings_restart_to_update(weak_view, state),
        UiEvent::UpdateCheckFinished(result) => {
            update::on_update_check_finished(weak_view, state, result)
        }
        UiEvent::UpdateInstallFinished(result) => {
            update::on_update_install_finished(weak_view, state, result)
        }
        UiEvent::SettingsMoveScope { id, delta } => {
            settings::on_settings_move_scope(weak_view, state, id, delta)
        }
        UiEvent::SettingsMoveMatchPriority { id, delta } => {
            settings::on_settings_move_match_priority(weak_view, state, id, delta)
        }
        UiEvent::SettingsSetScopeHotkey { id, spec } => {
            hotkeys::on_settings_set_scope_hotkey(weak_view, state, id, spec)
        }
        UiEvent::SettingsAddQuickLink {
            keyword,
            title,
            url_template,
        } => settings::on_settings_add_quick_link(weak_view, state, keyword, title, url_template),
        UiEvent::SettingsRemoveQuickLink(keyword) => {
            settings::on_settings_remove_quick_link(weak_view, state, keyword)
        }
        UiEvent::SettingsClearSearchHistory => {
            settings::on_settings_clear_search_history(weak_view, state)
        }
        UiEvent::SettingsResetFrecency => settings::on_settings_reset_frecency(weak_view, state),
        UiEvent::SettingsOpenAbout => settings::on_settings_open_about(weak_view, state),
        UiEvent::OpenPathFailed { path, error } => {
            window::on_open_path_failed(weak_view, state, path, error)
        }
    }
}
