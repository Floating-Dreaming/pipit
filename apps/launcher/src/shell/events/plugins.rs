//! Plugin management events emitted by settings.
use super::prelude::*;
pub(crate) fn on_settings_toggle_plugin(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        toggle_plugin_setting(&view, state, &id, enabled);
    }
}

pub(crate) fn on_settings_pick_plugin_package(weak_view: &LauncherHandle) {
    if let Some(view) = weak_view.upgrade() {
        let picker = view.settings_picker_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-pick-pkg".to_owned())
            .spawn(move || {
                if let Some(path) = pipit_platform_windows::pick_pipitpkg_file() {
                    picker.set_install_pkg_path(path.to_string_lossy().into_owned());
                }
            });
    }
}

pub(crate) fn on_settings_install_plugin_package(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    path: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let trimmed = path.trim().trim_matches('"');
        if trimmed.is_empty() {
            view.set_settings_feedback("请输入 .pipitpkg 插件包文件路径", true);
            return;
        }
        match bundled_plugins::install_package_for_current_profile(std::path::Path::new(trimmed)) {
            Ok(pkg) => {
                reload_installed_plugins(&view, state);
                sync_tray_items(&view, state);
                view.clear_settings_inputs(false, false, true);
                let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                apply_current_theme(&view, state);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                let feedback = if pkg.kind == plugin_packages::PluginKind::Theme {
                    format!(
                        "已安装主题插件 {} v{}，可在「外观」中切换",
                        pkg.name, pkg.version
                    )
                } else {
                    format!("已安装插件 {} v{}", pkg.name, pkg.version)
                };
                let (feedback, is_error) = match scope_hotkey_warnings_suffix(&scope_warnings) {
                    Some(warning) => (format!("{feedback}；{warning}"), true),
                    None => (feedback, false),
                };
                view.set_settings_feedback(&feedback, is_error);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_toggle_third_party_plugin(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    enabled: bool,
) {
    if let Some(view) = weak_view.upgrade() {
        if enabled {
            let issues = state
                .borrow()
                .installed_plugins
                .iter()
                .find(|plugin| plugin.package.id == id)
                .map(plugin_packages::plugin_permission_issues)
                .unwrap_or_default();
            if !issues.is_empty() {
                view.set_settings_feedback(&format!("无法启用插件：{}", issues.join("；")), true);
                return;
            }
        }
        match plugin_packages::set_plugin_enabled(&id, enabled) {
            Ok(()) => {
                reload_installed_plugins(&view, state);
                sync_tray_items(&view, state);
                let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                apply_current_theme(&view, state);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                let feedback = if enabled {
                    "已启用插件"
                } else {
                    "已停用插件"
                };
                let (feedback, is_error) = match scope_hotkey_warnings_suffix(&scope_warnings) {
                    Some(warning) => (format!("{feedback}；{warning}"), true),
                    None => (feedback.to_owned(), false),
                };
                view.set_settings_feedback(&feedback, is_error);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_uninstall_third_party_plugin(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let optional_name = state
            .borrow()
            .installed_plugins
            .iter()
            .find(|plugin| {
                plugin.package.id == id
                    && plugin.bundled_policy == Some(bundled_plugins::BundledPolicy::Optional)
            })
            .map(|plugin| plugin.package.name.clone());
        if let Some(name) = optional_name.as_deref()
            && !pipit_platform_windows::confirm(
                "卸载内置插件",
                &optional_uninstall_confirmation_message(name),
            )
        {
            view.set_settings_feedback("已取消卸载内置插件", false);
            return;
        }
        match bundled_plugins::uninstall_plugin_for_current_profile(&id) {
            Ok(()) => {
                let theme_save_error = {
                    let mut state_ref = state.borrow_mut();
                    state_ref.plugin_service.unload_plugin(id.clone(), true);
                    if state_ref.settings.active_theme == id {
                        state_ref.settings.active_theme = "builtin.default".to_owned();
                        state_ref.settings.save().err()
                    } else {
                        None
                    }
                };
                reload_installed_plugins(&view, state);
                sync_tray_items(&view, state);
                let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                apply_current_theme(&view, state);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                let base_feedback = match optional_name.as_deref() {
                    Some(name) => {
                        format!("已卸载内置插件「{name}」，可在插件中心底部恢复")
                    }
                    None => "插件已卸载".to_owned(),
                };
                let (mut feedback, mut is_error) =
                    match scope_hotkey_warnings_suffix(&scope_warnings) {
                        Some(warning) => (format!("{base_feedback}；{warning}"), true),
                        None => (base_feedback, false),
                    };
                if let Some(error) = theme_save_error {
                    feedback = format!("{feedback}；主题已重置但设置未能保存：{error}");
                    is_error = true;
                }
                view.set_settings_feedback(&feedback, is_error);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_restore_bundled_plugin(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
) {
    if let Some(view) = weak_view.upgrade() {
        match bundled_plugins::restore_optional_plugin_for_current_profile(&id) {
            Ok(pkg) => {
                reload_installed_plugins(&view, state);
                sync_tray_items(&view, state);
                let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                apply_current_theme(&view, state);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                let base_feedback = if pkg.settings.iter().any(|spec| spec.secret) {
                    format!(
                        "已恢复内置插件「{}」，请重新填写 AppKey 与 AppSecret",
                        pkg.name
                    )
                } else {
                    format!("已恢复内置插件「{}」", pkg.name)
                };
                let (feedback, is_error) = match scope_hotkey_warnings_suffix(&scope_warnings) {
                    Some(warning) => (format!("{base_feedback}；{warning}"), true),
                    None => (base_feedback, false),
                };
                view.set_settings_feedback(&feedback, is_error);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}

pub(crate) fn on_settings_save_plugin_setting(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    plugin_id: String,
    key: String,
    value: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let package = state
            .borrow()
            .installed_plugins
            .iter()
            .find(|p| p.package.id == plugin_id)
            .map(|p| p.package.clone());
        let Some(package) = package else {
            view.set_settings_feedback("未找到对应的已安装插件", true);
            return;
        };
        match plugin_packages::save_plugin_setting_for_package(&package, &key, &value) {
            Ok(()) => {
                reload_installed_plugins(&view, state);
                state
                    .borrow_mut()
                    .plugin_runtime
                    .refresh_secret_keys(&plugin_id);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                view.set_settings_feedback("插件配置已保存", false);
            }
            Err(error) => view.set_settings_feedback(&error, true),
        }
    }
}
