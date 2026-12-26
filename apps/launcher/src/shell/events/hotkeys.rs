//! Global/scope hotkey events.
use super::prelude::*;
pub(crate) fn on_settings_apply_hotkey(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    spec_text: String,
) {
    if let Some(view) = weak_view.upgrade() {
        cancel_hotkey_recording(&view, state);
        apply_hotkey_setting(&view, state, &spec_text);
    }
}

pub(crate) fn on_settings_start_hotkey_recording(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade() {
        start_hotkey_recording(&view, state);
    }
}

pub(crate) fn on_settings_cancel_hotkey_recording(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
) {
    if let Some(view) = weak_view.upgrade() {
        cancel_hotkey_recording(&view, state);
    }
}

pub(crate) fn on_settings_set_scope_hotkey(
    weak_view: &LauncherHandle,
    state: &Rc<RefCell<AppState>>,
    id: String,
    spec: String,
) {
    if let Some(view) = weak_view.upgrade() {
        let trimmed = spec.trim();
        let edit = if trimmed.is_empty() {
            ScopeHotkeyEdit::Clear {
                scope_id: id.clone(),
            }
        } else {
            let parsed =
                match HotkeySpec::parse(crate::settings::current_hotkey_platform(), trimmed) {
                    Ok(s) if s.is_valid() => s,
                    Ok(_) => {
                        view.set_settings_feedback(
                            &format!("快捷键至少需要一个修饰键（{}）", hotkey_modifier_hint()),
                            true,
                        );
                        return;
                    }
                    Err(e) => {
                        view.set_settings_feedback(&hotkey_parse_feedback(&e), true);
                        return;
                    }
                };
            if scope_hotkey_conflicts_with_main(&state.borrow().settings, parsed) {
                view.set_settings_feedback("该热键已被主唤起快捷键占用", true);
                return;
            }
            if !state.borrow().settings.scope_hotkeys.contains_key(&id)
                && state.borrow().settings.scope_hotkeys.len() >= crate::settings::MAX_SCOPE_HOTKEYS
            {
                view.set_settings_feedback("作用域热键数量已达上限（最多 16 个）", true);
                return;
            }
            ScopeHotkeyEdit::Set {
                scope_id: id.clone(),
                spec: parsed,
            }
        };
        let platform = HotkeyPlatform::current();
        let result = {
            let mut state_ref = state.borrow_mut();
            let activation = state_ref.activation_handle.clone();
            let AppState {
                core,
                scope_hotkeys_guards,
                ..
            } = &mut *state_ref;
            apply_scope_hotkey_edit(
                &mut core.settings,
                scope_hotkeys_guards,
                |guard| guard.spec(),
                edit,
                |scope_id, spec| register_scope_hotkey(&activation, scope_id, spec),
                |candidate| candidate.save(),
            )
        };
        match &result {
            Ok(success) => {
                let message = scope_hotkey_edit_feedback(platform, success);
                view.set_settings_feedback(&message, false);
            }
            Err(failure) => {
                let message = scope_hotkey_failure_feedback(platform, failure);
                view.set_settings_feedback(&message, true);
            }
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}
