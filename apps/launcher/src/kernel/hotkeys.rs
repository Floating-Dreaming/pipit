//! Hotkey domain logic: scope hotkey edits/synchronisation, transactional
//! main-hotkey rebinding and parse feedback. Registration and capture handles
//! are injected as closures by the shell; only pure presentation/value types
//! from the hotkey protocol/platform facade are used.

use std::collections::HashMap;

use pipit_platform::{
    HotkeyPlatform, HotkeyRegistrationError, hotkey_label_for, hotkey_modifier_hint,
};
use pipit_protocol::hotkey::HotkeySpec;

use crate::settings::AppSettings;

pub(crate) fn scope_hotkey_conflicts_with_main(settings: &AppSettings, spec: HotkeySpec) -> bool {
    settings.hotkey == spec
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScopeHotkeyEdit {
    Set { scope_id: String, spec: HotkeySpec },
    Clear { scope_id: String },
}

#[derive(Debug)]
pub(crate) enum ScopeHotkeyEditError {
    Register(HotkeyRegistrationError),
    Save(String),
}

#[derive(Debug)]
pub(crate) struct ScopeHotkeyEditFailure {
    pub(crate) scope_id: String,
    pub(crate) spec: Option<HotkeySpec>,
    pub(crate) error: ScopeHotkeyEditError,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScopeHotkeyEditSuccess {
    pub(crate) scope_id: String,
    pub(crate) spec: Option<HotkeySpec>,
    pub(crate) changed: bool,
}

pub(crate) fn scope_hotkey_edit_feedback(
    platform: HotkeyPlatform,
    success: &ScopeHotkeyEditSuccess,
) -> String {
    match success.spec {
        Some(spec) if success.changed => {
            format!("已绑定作用域热键 {}", hotkey_label_for(platform, spec))
        }
        Some(spec) => format!("作用域热键已是 {}", hotkey_label_for(platform, spec)),
        None => "已清除作用域热键".to_owned(),
    }
}

pub(crate) fn scope_hotkey_failure_feedback(
    platform: HotkeyPlatform,
    failure: &ScopeHotkeyEditFailure,
) -> String {
    match &failure.error {
        ScopeHotkeyEditError::Register(error) => {
            let label = failure
                .spec
                .map(|spec| hotkey_label_for(platform, spec))
                .unwrap_or_default();
            format!(
                "作用域 {} 注册失败：{}",
                failure.scope_id,
                error.user_message(platform, &label)
            )
        }
        ScopeHotkeyEditError::Save(error) => {
            format!("无法保存作用域热键设置：{error}；已保留原配置与热键")
        }
    }
}

pub(crate) fn apply_scope_hotkey_edit<G>(
    settings: &mut AppSettings,
    guards: &mut HashMap<String, G>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    edit: ScopeHotkeyEdit,
    register: impl FnOnce(&str, HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    save: impl FnOnce(&AppSettings) -> Result<(), String>,
) -> Result<ScopeHotkeyEditSuccess, ScopeHotkeyEditFailure> {
    match edit {
        ScopeHotkeyEdit::Set { scope_id, spec } => {
            if !spec.is_valid() {
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: Some(spec),
                    error: ScopeHotkeyEditError::Register(HotkeyRegistrationError::Invalid),
                });
            }
            let existing_same_guard = guards
                .get(&scope_id)
                .is_some_and(|guard| guard_spec(guard) == spec);
            let same_settings = settings.scope_hotkeys.get(&scope_id) == Some(&spec);
            if existing_same_guard && same_settings {
                return Ok(ScopeHotkeyEditSuccess {
                    scope_id,
                    spec: Some(spec),
                    changed: false,
                });
            }
            let new_guard = if existing_same_guard {
                None
            } else {
                match register(&scope_id, spec) {
                    Ok(guard) => Some(guard),
                    Err(error) => {
                        return Err(ScopeHotkeyEditFailure {
                            scope_id,
                            spec: Some(spec),
                            error: ScopeHotkeyEditError::Register(error),
                        });
                    }
                }
            };
            let mut candidate = settings.clone();
            candidate.set_scope_hotkey(scope_id.clone(), spec);
            if let Err(error) = save(&candidate) {
                drop(new_guard);
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: Some(spec),
                    error: ScopeHotkeyEditError::Save(error),
                });
            }
            if let Some(new_guard) = new_guard {
                let old_guard = guards.insert(scope_id.clone(), new_guard);
                drop(old_guard);
            }
            *settings = candidate;
            Ok(ScopeHotkeyEditSuccess {
                scope_id,
                spec: Some(spec),
                changed: true,
            })
        }
        ScopeHotkeyEdit::Clear { scope_id } => {
            if !settings.scope_hotkeys.contains_key(&scope_id) {
                return Ok(ScopeHotkeyEditSuccess {
                    scope_id,
                    spec: None,
                    changed: false,
                });
            }
            let mut candidate = settings.clone();
            candidate.clear_scope_hotkey(&scope_id);
            if let Err(error) = save(&candidate) {
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: None,
                    error: ScopeHotkeyEditError::Save(error),
                });
            }
            *settings = candidate;
            let old_guard = guards.remove(&scope_id);
            drop(old_guard);
            Ok(ScopeHotkeyEditSuccess {
                scope_id,
                spec: None,
                changed: true,
            })
        }
    }
}

pub(crate) fn sync_scope_hotkeys<G>(
    mut old_guards: HashMap<String, G>,
    desired: Vec<(String, HotkeySpec)>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    mut register: impl FnMut(&str, HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    platform: HotkeyPlatform,
) -> (HashMap<String, G>, Vec<(String, String)>) {
    let desired_ids: std::collections::HashSet<String> = desired
        .iter()
        .map(|(scope_id, _)| scope_id.clone())
        .collect();
    old_guards.retain(|scope_id, _| desired_ids.contains(scope_id));
    let mut next_guards = HashMap::new();
    let mut warnings = Vec::new();
    for (scope_id, spec) in desired {
        if old_guards
            .get(&scope_id)
            .is_some_and(|guard| guard_spec(guard) == spec)
        {
            let guard = old_guards.remove(&scope_id).expect("guard checked above");
            next_guards.insert(scope_id, guard);
            continue;
        }
        let label = hotkey_label_for(platform, spec);
        match register(&scope_id, spec) {
            Ok(guard) => {
                let old_guard = old_guards.remove(&scope_id);
                next_guards.insert(scope_id, guard);
                drop(old_guard);
            }
            Err(error) => {
                warnings.push((
                    scope_id.clone(),
                    format!(
                        "作用域 {scope_id}：{}",
                        error.user_message(platform, &label)
                    ),
                ));
                if let Some(old_guard) = old_guards.remove(&scope_id) {
                    next_guards.insert(scope_id, old_guard);
                }
            }
        }
    }
    drop(old_guards);
    (next_guards, warnings)
}

pub(crate) fn scope_hotkey_warnings_suffix(warnings: &[(String, String)]) -> Option<String> {
    (!warnings.is_empty()).then(|| {
        format!(
            "作用域热键警告：{}",
            warnings
                .iter()
                .map(|(_, warning)| warning.as_str())
                .collect::<Vec<_>>()
                .join("；")
        )
    })
}

pub(crate) fn hotkey_parse_feedback(error: &str) -> String {
    if error == "快捷键至少需要一个修饰键" {
        format!("{error}（{}）", hotkey_modifier_hint())
    } else {
        error.to_owned()
    }
}

pub(crate) fn register_startup_hotkey<G>(
    desired: HotkeySpec,
    register: impl FnOnce(HotkeySpec) -> Result<G, HotkeyRegistrationError>,
) -> Result<G, HotkeyRegistrationError> {
    register(desired)
}

pub(crate) enum HotkeyRebindError {
    Register(HotkeyRegistrationError),
    Save(String),
}

pub(crate) struct HotkeyRebindSuccess<G> {
    pub(crate) spec: HotkeySpec,
    pub(crate) guard: G,
    pub(crate) changed: bool,
}

pub(crate) struct HotkeyRebindFailure<G> {
    pub(crate) spec: HotkeySpec,
    pub(crate) guard: Option<G>,
    pub(crate) error: HotkeyRebindError,
}

pub(crate) fn transactional_rebind_hotkey<G>(
    current_spec: HotkeySpec,
    current_guard: Option<G>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    new_spec: HotkeySpec,
    register: impl FnOnce(HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    save: impl FnOnce(HotkeySpec) -> Result<(), String>,
) -> Result<HotkeyRebindSuccess<G>, HotkeyRebindFailure<G>> {
    if current_guard
        .as_ref()
        .is_some_and(|guard| guard_spec(guard) == new_spec)
    {
        return Ok(HotkeyRebindSuccess {
            spec: current_spec,
            guard: current_guard.expect("guard checked above"),
            changed: false,
        });
    }
    let new_guard = match register(new_spec) {
        Ok(guard) => guard,
        Err(error) => {
            return Err(HotkeyRebindFailure {
                spec: current_spec,
                guard: current_guard,
                error: HotkeyRebindError::Register(error),
            });
        }
    };
    if let Err(error) = save(new_spec) {
        drop(new_guard);
        return Err(HotkeyRebindFailure {
            spec: current_spec,
            guard: current_guard,
            error: HotkeyRebindError::Save(error),
        });
    }
    drop(current_guard);
    Ok(HotkeyRebindSuccess {
        spec: new_spec,
        guard: new_guard,
        changed: true,
    })
}

pub(crate) fn release_hotkey_capture<C>(capture: &mut Option<C>) -> bool {
    capture.take().is_some()
}

#[cfg(test)]
#[path = "tests/hotkeys.rs"]
mod tests;
