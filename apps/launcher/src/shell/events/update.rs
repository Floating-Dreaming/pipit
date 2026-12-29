//! In-app updater events: background check/download workers, About page
//! state updates, and restart-to-update.

use super::prelude::*;
use crate::update::{
    StartupApply, UpdatePhase, apply_pending_staged_update, apply_staged, check_for_update,
    check_latest_release, cleanup_stale_backups, download_and_stage, release_page_url,
    staging_dir_for, update_check_enabled, update_root_dir, updates_enabled,
};
use pipit_ui::{LauncherWindow, UpdateCheckSummary, UpdateInstallSummary};

fn install_dir() -> Result<std::path::PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|error| format!("无法定位 Pipit 可执行文件：{error}"))?;
    exe.parent()
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| "找不到 Pipit 安装目录".to_owned())
}

fn data_dir() -> Result<std::path::PathBuf, String> {
    pipit_platform_windows::paths::current()
        .map(|paths| paths.data_dir().to_path_buf())
        .ok_or_else(|| "找不到 Pipit 数据目录".to_owned())
}

/// Removes `.old` / `.new` leftovers from a previous update at startup.
pub(crate) fn cleanup_startup_backups() {
    if let Ok(dir) = install_dir() {
        cleanup_stale_backups(&dir);
    }
}

/// Applies a verified staged update newer than the running version at startup,
/// before the UI is created. Returns `Ok(Some(_))` when files were installed
/// and the caller should relaunch the replaced executable. Platforms without
/// an update transport (or releases without update assets) never apply staged
/// updates.
pub(crate) fn apply_startup_update() -> Result<Option<StartupApply>, String> {
    if !updates_enabled() {
        return Ok(None);
    }
    let install_dir = install_dir()?;
    let data_dir = data_dir()?;
    apply_pending_staged_update(
        env!("CARGO_PKG_VERSION"),
        &update_root_dir(&data_dir),
        &install_dir,
    )
}

/// Launches the current executable with the same arguments. The caller must
/// release the single-instance guard before calling this.
pub(crate) fn relaunch_current_exe() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("无法定位可执行文件：{error}"))?;
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn apply_phase(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, phase: UpdatePhase) {
    state.borrow_mut().update_phase = phase;
    // The updater state travels inside the settings snapshot so the About
    // page and the settings "关于 Pipit" hint stay in sync with one refresh.
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

/// Starts the startup background check when `update.auto_check` is enabled
/// and no check has run yet in this session.
pub(crate) fn maybe_start_auto_check(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    if !update_check_enabled() {
        return;
    }
    let enabled = state.borrow().settings.update_auto_check;
    if !enabled {
        return;
    }
    start_check(weak_view, state);
}

fn start_check(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if !update_check_enabled() {
        apply_phase(&view, state, UpdatePhase::Unsupported);
        return;
    }
    if state.borrow().update_phase.is_busy() {
        return;
    }
    apply_phase(&view, state, UpdatePhase::Checking);
    let full_update = updates_enabled();
    let install_dir = if full_update {
        match install_dir() {
            Ok(dir) => Some(dir),
            Err(error) => {
                apply_phase(&view, state, UpdatePhase::check_failed(&error));
                return;
            }
        }
    } else {
        None
    };
    let plugin_handle = view.plugin_handle();
    let spawn = std::thread::Builder::new()
        .name("pipit-update-check".to_owned())
        .spawn(move || {
            let result = match install_dir {
                Some(install_dir) => check_for_update(&install_dir, env!("CARGO_PKG_VERSION"))
                    .map(|check| check.summary()),
                None => check_latest_release(env!("CARGO_PKG_VERSION")),
            };
            plugin_handle.report(UiEvent::UpdateCheckFinished(result));
        });
    if let Err(error) = spawn {
        apply_phase(
            &view,
            state,
            UpdatePhase::check_failed(&format!("无法启动后台检查：{error}")),
        );
    }
}

pub(crate) fn on_settings_check_update(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>) {
    start_check(weak_view, state);
}

pub(crate) fn on_settings_open_update_download(
    _weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    let tag = match &state.borrow().update_phase {
        UpdatePhase::Available(summary) => summary.tag.clone(),
        _ => return,
    };
    let Ok(url) = release_page_url(&tag) else {
        return;
    };
    let _ = pipit_platform_windows::open_url(&url);
}

pub(crate) fn on_update_check_finished(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    result: Result<UpdateCheckSummary, String>,
) {
    if let Some(view) = weak_view.upgrade() {
        // Preserve a staged update for the same release if a stale check
        // result arrives after staging finished.
        let phase = {
            let state_ref = state.borrow();
            state_ref.update_phase.clone().after_check_result(result)
        };
        apply_phase(&view, state, phase);
    }
}

pub(crate) fn on_settings_install_update(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    if !updates_enabled() {
        apply_phase(&view, state, UpdatePhase::Unsupported);
        return;
    }
    let summary = {
        let state_ref = state.borrow();
        match &state_ref.update_phase {
            UpdatePhase::Available(summary) => summary.clone(),
            _ => return,
        }
    };
    apply_phase(&view, state, UpdatePhase::Downloading(summary));
    let install_dir = match install_dir() {
        Ok(dir) => dir,
        Err(error) => {
            apply_phase(&view, state, UpdatePhase::install_failed(&error));
            return;
        }
    };
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(error) => {
            apply_phase(&view, state, UpdatePhase::install_failed(&error));
            return;
        }
    };
    let update_root = update_root_dir(&data_dir);
    let plugin_handle = view.plugin_handle();
    let spawn = std::thread::Builder::new()
        .name("pipit-update-install".to_owned())
        .spawn(move || {
            let result = (|| -> Result<UpdateInstallSummary, String> {
                // Re-check on the worker thread so the download plan always
                // matches the latest manifest and the current install state.
                let check = check_for_update(&install_dir, env!("CARGO_PKG_VERSION"))?;
                if !check.available {
                    return Err("当前已是最新版本，无需更新".to_owned());
                }
                download_and_stage(&check, &update_root)?;
                Ok(UpdateInstallSummary {
                    version: check.latest_version,
                    files: check.files.len(),
                })
            })();
            plugin_handle.report(UiEvent::UpdateInstallFinished(result));
        });
    if let Err(error) = spawn {
        apply_phase(
            &view,
            state,
            UpdatePhase::install_failed(&format!("无法启动后台下载：{error}")),
        );
    }
}

pub(crate) fn on_update_install_finished(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    result: Result<UpdateInstallSummary, String>,
) {
    if let Some(view) = weak_view.upgrade() {
        let phase = UpdatePhase::from_install_result(result);
        apply_phase(&view, state, phase);
    }
}

pub(crate) fn on_settings_restart_to_update(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    let Some(view) = weak_view.upgrade() else {
        return;
    };
    let version = match &state.borrow().update_phase {
        UpdatePhase::Staged { version, .. } => version.clone(),
        _ => return,
    };
    let install_dir = match install_dir() {
        Ok(dir) => dir,
        Err(error) => {
            apply_phase(&view, state, UpdatePhase::apply_failed(&error));
            return;
        }
    };
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(error) => {
            apply_phase(&view, state, UpdatePhase::apply_failed(&error));
            return;
        }
    };
    let staging = staging_dir_for(&update_root_dir(&data_dir), &version);
    if let Err(error) = apply_staged(&staging, &install_dir) {
        apply_phase(&view, state, UpdatePhase::apply_failed(&error));
        return;
    }
    let exe = std::env::current_exe();
    // Release the single-instance mutex before launching the replacement so
    // the new process becomes the primary instance instead of waking this one.
    state.borrow_mut().instance_guard = None;
    let launch_error = match exe {
        Ok(exe) => std::process::Command::new(&exe)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string()),
        Err(error) => Err(format!("无法定位可执行文件：{error}")),
    };
    match launch_error {
        Ok(()) => {
            let _ = slint::quit_event_loop();
        }
        Err(error) => {
            // Best effort: keep this process as the single instance if the
            // replacement could not be launched.
            let activation = view.activation_handle();
            if let Ok(pipit_platform_windows::InstanceAcquisition::Primary(guard)) =
                pipit_platform_windows::acquire_single_instance(move || activation.show())
            {
                state.borrow_mut().instance_guard = Some(guard);
            }
            apply_phase(&view, state, UpdatePhase::restart_failed(&error));
        }
    }
}
