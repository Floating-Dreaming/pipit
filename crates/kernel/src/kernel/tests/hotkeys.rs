//! Unit tests for `kernel::hotkeys`.

use super::*;
use crate::kernel::test_support::*;
use crate::settings::AppSettings;
use pipit_protocol::hotkey::HotkeyPlatform as HotkeySpecPlatform;
use pipit_protocol::hotkey::HotkeySpec;
use pipit_protocol::hotkey_presentation::{HotkeyPlatform, HotkeyRegistrationError};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

struct FakeHotkeyGuard {
    spec: HotkeySpec,
    dropped: Rc<Cell<bool>>,
}

impl FakeHotkeyGuard {
    fn new(spec: HotkeySpec) -> Self {
        Self {
            spec,
            dropped: Rc::new(Cell::new(false)),
        }
    }
}

impl Drop for FakeHotkeyGuard {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}

#[test]
fn startup_hotkey_failure_does_not_try_a_fallback_or_rewrite_settings() {
    let saved = windows_spec("Alt+Space");
    let settings_hotkey = saved;
    let attempts = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = Rc::clone(&attempts);
    let result = register_startup_hotkey(saved, move |spec| -> Result<FakeHotkeyGuard, _> {
        log.borrow_mut().push(spec.canonical());
        Err(HotkeyRegistrationError::Conflict)
    });
    assert!(matches!(result, Err(HotkeyRegistrationError::Conflict)));
    assert_eq!(attempts.borrow().as_slice(), ["Alt+Space"]);
    assert_eq!(settings_hotkey, HotkeySpec::default_windows());
}

#[test]
fn transactional_rebind_keeps_old_guard_and_settings_when_register_fails() {
    let old_spec = windows_spec("Alt+Space");
    let new_spec = windows_spec("Ctrl+Alt+Q");
    let old_guard = FakeHotkeyGuard::new(old_spec);
    let old_dropped = Rc::clone(&old_guard.dropped);
    let saves = Rc::new(Cell::new(0));
    let save_counter = Rc::clone(&saves);
    let result = transactional_rebind_hotkey(
        old_spec,
        Some(old_guard),
        |guard| guard.spec,
        new_spec,
        |spec| {
            assert_eq!(spec, new_spec);
            assert!(!old_dropped.get());
            Err(HotkeyRegistrationError::Conflict)
        },
        |_| {
            save_counter.set(save_counter.get() + 1);
            Ok(())
        },
    );
    let failure = match result {
        Ok(_) => panic!("registration must fail"),
        Err(failure) => failure,
    };
    assert!(matches!(
        failure.error,
        HotkeyRebindError::Register(HotkeyRegistrationError::Conflict)
    ));
    assert_eq!(failure.spec, old_spec);
    let guard = failure.guard.expect("old guard must remain active");
    assert_eq!(guard.spec, old_spec);
    assert!(!old_dropped.get());
    assert_eq!(saves.get(), 0);
}

#[test]
fn transactional_rebind_keeps_old_guard_when_save_fails() {
    let old_spec = windows_spec("Alt+Space");
    let new_spec = windows_spec("Alt+Q");
    let old_guard = FakeHotkeyGuard::new(old_spec);
    let old_dropped = Rc::clone(&old_guard.dropped);
    let new_dropped = Rc::new(Cell::new(false));
    let new_dropped_in_register = Rc::clone(&new_dropped);
    let result = transactional_rebind_hotkey(
        old_spec,
        Some(old_guard),
        |guard| guard.spec,
        new_spec,
        move |spec| {
            Ok(FakeHotkeyGuard {
                spec,
                dropped: new_dropped_in_register,
            })
        },
        |spec| {
            assert_eq!(spec, new_spec);
            assert!(!old_dropped.get());
            Err("disk full".to_owned())
        },
    );
    let failure = match result {
        Ok(_) => panic!("saving must fail"),
        Err(failure) => failure,
    };
    assert!(matches!(
        failure.error,
        HotkeyRebindError::Save(ref message) if message == "disk full"
    ));
    assert_eq!(failure.spec, old_spec);
    let guard = failure.guard.expect("old guard must remain active");
    assert_eq!(guard.spec, old_spec);
    assert!(!old_dropped.get());
    assert!(new_dropped.get());
}

#[test]
fn transactional_rebind_same_active_spec_is_idempotent() {
    let spec = windows_spec("Win+Space");
    let guard = FakeHotkeyGuard::new(spec);
    let dropped = Rc::clone(&guard.dropped);
    let register_called = Rc::new(Cell::new(false));
    let register_flag = Rc::clone(&register_called);
    let save_called = Rc::new(Cell::new(false));
    let save_flag = Rc::clone(&save_called);
    let result = transactional_rebind_hotkey(
        spec,
        Some(guard),
        |guard| guard.spec,
        spec,
        move |_| -> Result<FakeHotkeyGuard, _> {
            register_flag.set(true);
            Err(HotkeyRegistrationError::Conflict)
        },
        |_| {
            save_flag.set(true);
            Ok(())
        },
    );
    let success = match result {
        Ok(success) => success,
        Err(_) => panic!("same active spec must succeed"),
    };
    assert!(!success.changed);
    assert_eq!(success.spec, spec);
    assert_eq!(success.guard.spec, spec);
    assert!(!register_called.get());
    assert!(!save_called.get());
    assert!(!dropped.get());
    drop(success.guard);
    assert!(dropped.get());
}

#[test]
fn transactional_rebind_replaces_guard_only_after_save_succeeds() {
    let old_spec = windows_spec("Alt+Space");
    let new_spec = windows_spec("Alt+Q");
    let old_guard = FakeHotkeyGuard::new(old_spec);
    let old_dropped = Rc::clone(&old_guard.dropped);
    let old_dropped_for_register = Rc::clone(&old_dropped);
    let new_dropped = Rc::new(Cell::new(false));
    let new_dropped_in_register = Rc::clone(&new_dropped);
    let result = transactional_rebind_hotkey(
        old_spec,
        Some(old_guard),
        |guard| guard.spec,
        new_spec,
        move |spec| {
            assert!(!old_dropped_for_register.get());
            Ok(FakeHotkeyGuard {
                spec,
                dropped: new_dropped_in_register,
            })
        },
        |spec| {
            assert_eq!(spec, new_spec);
            assert!(!old_dropped.get());
            assert!(!new_dropped.get());
            Ok(())
        },
    );
    let success = match result {
        Ok(success) => success,
        Err(_) => panic!("valid rebind must succeed"),
    };
    assert!(success.changed);
    assert_eq!(success.spec, new_spec);
    assert_eq!(success.guard.spec, new_spec);
    assert!(old_dropped.get());
    assert!(!new_dropped.get());
}

#[test]
fn preset_application_releases_capture_first_and_repeated_cancel_is_idempotent() {
    let mut capture = Some(());
    let order = Rc::new(RefCell::new(Vec::new()));
    if release_hotkey_capture(&mut capture) {
        order.borrow_mut().push("cancel");
    }
    order.borrow_mut().push("apply");
    assert_eq!(order.borrow().as_slice(), ["cancel", "apply"]);
    assert!(capture.is_none());
    assert!(!release_hotkey_capture(&mut capture));
    let snapshot = crate::kernel::settings::hotkey_snapshot_for(
        HotkeyPlatform::Windows,
        HotkeySpec::default_for(HotkeySpecPlatform::Windows),
        true,
        None,
        capture.is_some(),
    );
    assert!(!snapshot.recording);
}

#[test]
fn hotkey_snapshot_uses_platform_labels_presets_and_warning() {
    let mac_spec = macos_spec("Command+Space");
    let warning =
        HotkeyRegistrationError::Conflict.user_message(HotkeyPlatform::MacOs, "Command+Space");
    let mac = crate::kernel::settings::hotkey_snapshot_for(
        HotkeyPlatform::MacOs,
        mac_spec,
        false,
        Some(warning.as_str()),
        true,
    );
    assert_eq!(mac.canonical, "Command+Space");
    assert!(mac.recording);
    assert!(!mac.registered);
    assert!(mac.status_text.contains("未注册"));
    assert!(mac.warning.contains("Command+Space"));
    assert!(mac.warning.contains("Spotlight"));
    assert!(mac.warning.contains("系统设置 → 键盘 → 键盘快捷键 → 聚焦"));
    let mac_presets: Vec<_> = mac
        .presets
        .iter()
        .map(|preset| (preset.spec.as_str(), preset.label.as_str()))
        .collect();
    assert_eq!(
        mac_presets,
        [
            ("Option+Space", "Option+Space"),
            ("Control+Option+Space", "Control+Option+Space"),
            ("Option+Q", "Option+Q"),
            ("Control+Option+Q", "Control+Option+Q"),
        ]
    );
    assert!(
        mac.presets
            .iter()
            .all(|preset| !preset.label.contains("Win") && !preset.label.contains("Ctrl"))
    );

    let windows = crate::kernel::settings::hotkey_snapshot_for(
        HotkeyPlatform::Windows,
        HotkeySpec::default_for(HotkeySpecPlatform::Windows),
        true,
        None,
        false,
    );
    assert_eq!(windows.canonical, "Alt+Space");
    assert!(!windows.recording);
    assert!(windows.registered);
    assert_eq!(windows.status_text, "当前已注册");
    assert!(windows.warning.is_empty());
    let windows_presets: Vec<_> = windows
        .presets
        .iter()
        .map(|preset| (preset.spec.as_str(), preset.label.as_str()))
        .collect();
    assert_eq!(
        windows_presets,
        [
            ("Alt+Space", "Alt+Space"),
            ("Ctrl+Space", "Ctrl+Space"),
            ("Ctrl+Alt+Space", "Ctrl+Alt+Space"),
            ("Alt+Q", "Alt+Q"),
        ]
    );
}

#[derive(Default)]
struct FakeHotkeyBackend {
    active: HashMap<String, String>,
    dropped: usize,
}

struct FakeScopeGuard {
    scope_id: String,
    spec: HotkeySpec,
    backend: Rc<RefCell<FakeHotkeyBackend>>,
}

impl FakeScopeGuard {
    fn spec(&self) -> HotkeySpec {
        self.spec
    }
}

impl Drop for FakeScopeGuard {
    fn drop(&mut self) {
        let mut backend = self.backend.borrow_mut();
        let key = self.spec.canonical();
        if backend.active.get(&key) == Some(&self.scope_id) {
            backend.active.remove(&key);
        }
        backend.dropped += 1;
    }
}

fn fake_scope_registrar(
    backend: &Rc<RefCell<FakeHotkeyBackend>>,
) -> impl Fn(&str, HotkeySpec) -> Result<FakeScopeGuard, HotkeyRegistrationError> {
    let backend_rc = Rc::clone(backend);
    move |scope_id, spec| {
        let guard_backend = Rc::clone(&backend_rc);
        let key = spec.canonical();
        let mut backend = backend_rc.borrow_mut();
        if backend.active.contains_key(&key) {
            return Err(HotkeyRegistrationError::Conflict);
        }
        backend.active.insert(key, scope_id.to_owned());
        Ok(FakeScopeGuard {
            scope_id: scope_id.to_owned(),
            spec,
            backend: guard_backend,
        })
    }
}

fn settings_with_scope(scope_id: &str, spec: &str) -> AppSettings {
    let mut settings = AppSettings::default();
    settings
        .scope_hotkeys
        .insert(scope_id.to_owned(), windows_spec(spec));
    settings
}

#[test]
fn scope_hotkey_cross_scope_conflict_keeps_old_guard_and_settings() {
    let files_spec = windows_spec("Alt+F");
    let mut settings = settings_with_scope("files", "Alt+F");
    let before = settings.clone();
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", files_spec).unwrap(),
    );
    let save_called = Rc::new(Cell::new(false));
    let save_flag = Rc::clone(&save_called);
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Set {
            scope_id: "apps".to_owned(),
            spec: files_spec,
        },
        fake_scope_registrar(&backend),
        |_| {
            save_flag.set(true);
            Ok(())
        },
    );
    let failure = match result {
        Ok(_) => panic!("cross-scope conflict must be rejected"),
        Err(failure) => failure,
    };
    assert!(matches!(
        failure.error,
        ScopeHotkeyEditError::Register(HotkeyRegistrationError::Conflict)
    ));
    let message = scope_hotkey_failure_feedback(HotkeyPlatform::Windows, &failure);
    assert!(message.contains("作用域 apps"));
    assert!(message.contains("Alt+F"));
    assert!(!message.contains("已绑定"));
    assert_eq!(settings, before);
    assert_eq!(settings.scope_hotkeys.get("files"), Some(&files_spec));
    assert!(!settings.scope_hotkeys.contains_key("apps"));
    assert!(guards.contains_key("files"));
    assert_eq!(guards.len(), 1);
    assert!(!save_called.get());
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+F").map(String::as_str),
        Some("files")
    );
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 0);
}

#[test]
fn scope_hotkey_save_failure_releases_new_guard_and_keeps_old_state() {
    let mut settings = settings_with_scope("files", "Alt+F");
    let before = settings.clone();
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", windows_spec("Alt+F")).unwrap(),
    );
    let new_spec = windows_spec("Alt+Q");
    let candidate_checked = Rc::new(Cell::new(false));
    let checked = Rc::clone(&candidate_checked);
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Set {
            scope_id: "apps".to_owned(),
            spec: new_spec,
        },
        fake_scope_registrar(&backend),
        |candidate| {
            checked.set(candidate.scope_hotkeys.get("apps") == Some(&new_spec));
            Err("disk full".to_owned())
        },
    );
    let failure = match result {
        Ok(_) => panic!("save failure must be reported"),
        Err(failure) => failure,
    };
    assert!(matches!(
        failure.error,
        ScopeHotkeyEditError::Save(ref message) if message == "disk full"
    ));
    let message = scope_hotkey_failure_feedback(HotkeyPlatform::Windows, &failure);
    assert!(message.contains("disk full"));
    assert!(message.contains("保留"));
    assert!(candidate_checked.get());
    assert_eq!(settings, before);
    assert_eq!(
        settings
            .scope_hotkeys
            .get("files")
            .map(|spec| spec.canonical()),
        Some("Alt+F".to_owned())
    );
    assert!(!settings.scope_hotkeys.contains_key("apps"));
    assert!(guards.contains_key("files"));
    assert_eq!(guards.len(), 1);
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+F").map(String::as_str),
        Some("files")
    );
    assert!(!backend.active.contains_key("Alt+Q"));
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 1);
}

#[test]
fn scope_hotkey_rebind_success_replaces_old_guard_and_saves() {
    let old_spec = windows_spec("Alt+F");
    let new_spec = windows_spec("Alt+Q");
    let mut settings = settings_with_scope("files", "Alt+F");
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", old_spec).unwrap(),
    );
    let saved = Rc::new(RefCell::new(None));
    let saved_candidate = Rc::clone(&saved);
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Set {
            scope_id: "files".to_owned(),
            spec: new_spec,
        },
        fake_scope_registrar(&backend),
        |candidate| {
            *saved_candidate.borrow_mut() = Some(candidate.clone());
            Ok(())
        },
    );
    let success = match result {
        Ok(success) => success,
        Err(_) => panic!("valid rebind must succeed"),
    };
    assert!(success.changed);
    assert_eq!(success.spec, Some(new_spec));
    let message = scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success);
    assert!(message.contains("已绑定作用域热键 Alt+Q"));
    assert_eq!(settings.scope_hotkeys.get("files"), Some(&new_spec));
    assert_eq!(saved_candidate.borrow().as_ref(), Some(&settings));
    assert_eq!(
        guards.get("files").map(FakeScopeGuard::spec),
        Some(new_spec)
    );
    assert_eq!(guards.len(), 1);
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+Q").map(String::as_str),
        Some("files")
    );
    assert!(!backend.active.contains_key("Alt+F"));
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 1);
}

#[test]
fn scope_hotkey_clear_save_failure_keeps_old_guard_active() {
    let files_spec = windows_spec("Alt+F");
    let mut settings = settings_with_scope("files", "Alt+F");
    let before = settings.clone();
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", files_spec).unwrap(),
    );
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Clear {
            scope_id: "files".to_owned(),
        },
        fake_scope_registrar(&backend),
        |_| Err("read-only".to_owned()),
    );
    let failure = match result {
        Ok(_) => panic!("clear save failure must be reported"),
        Err(failure) => failure,
    };
    assert!(matches!(
        failure.error,
        ScopeHotkeyEditError::Save(ref message) if message == "read-only"
    ));
    assert_eq!(settings, before);
    assert_eq!(settings.scope_hotkeys.get("files"), Some(&files_spec));
    assert!(guards.contains_key("files"));
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+F").map(String::as_str),
        Some("files")
    );
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 0);
}

#[test]
fn scope_hotkey_clear_success_releases_old_guard() {
    let files_spec = windows_spec("Alt+F");
    let mut settings = settings_with_scope("files", "Alt+F");
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", files_spec).unwrap(),
    );
    let saved_empty = Rc::new(Cell::new(false));
    let saved_flag = Rc::clone(&saved_empty);
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Clear {
            scope_id: "files".to_owned(),
        },
        fake_scope_registrar(&backend),
        |candidate| {
            saved_flag.set(candidate.scope_hotkeys.is_empty());
            Ok(())
        },
    );
    let success = match result {
        Ok(success) => success,
        Err(_) => panic!("clear must succeed"),
    };
    assert!(success.changed);
    assert_eq!(success.spec, None);
    assert_eq!(
        scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success),
        "已清除作用域热键"
    );
    assert!(saved_empty.get());
    assert!(settings.scope_hotkeys.is_empty());
    assert!(guards.is_empty());
    let backend = backend.borrow();
    assert!(backend.active.is_empty());
    assert_eq!(backend.dropped, 1);
}

#[test]
fn scope_hotkey_same_spec_is_idempotent_without_reregister_or_save() {
    let files_spec = windows_spec("Alt+F");
    let mut settings = settings_with_scope("files", "Alt+F");
    let before = settings.clone();
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut guards = HashMap::new();
    guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", files_spec).unwrap(),
    );
    let result = apply_scope_hotkey_edit(
        &mut settings,
        &mut guards,
        |guard| guard.spec(),
        ScopeHotkeyEdit::Set {
            scope_id: "files".to_owned(),
            spec: files_spec,
        },
        |_, _| -> Result<FakeScopeGuard, HotkeyRegistrationError> {
            panic!("idempotent set must not re-register")
        },
        |_| -> Result<(), String> { panic!("idempotent set must not save") },
    );
    let success = match result {
        Ok(success) => success,
        Err(_) => panic!("same spec must be idempotent"),
    };
    assert!(!success.changed);
    assert_eq!(success.spec, Some(files_spec));
    let message = scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success);
    assert!(message.contains("已是"));
    assert_eq!(settings, before);
    assert!(guards.contains_key("files"));
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+F").map(String::as_str),
        Some("files")
    );
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 0);
}

#[test]
fn scope_hotkey_main_conflict_and_rebuild_warnings_are_visible() {
    let mut settings = AppSettings::default();
    settings.hotkey = macos_spec("Command+Space");
    assert!(scope_hotkey_conflicts_with_main(
        &settings,
        macos_spec("Command+Space")
    ));
    assert!(!scope_hotkey_conflicts_with_main(
        &settings,
        macos_spec("Option+Space")
    ));

    let files_spec = windows_spec("Alt+F");
    let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
    let mut old_guards = HashMap::new();
    old_guards.insert(
        "files".to_owned(),
        fake_scope_registrar(&backend)("files", files_spec).unwrap(),
    );
    let (new_guards, warnings) = sync_scope_hotkeys(
        old_guards,
        vec![
            ("apps".to_owned(), files_spec),
            ("files".to_owned(), files_spec),
        ],
        |guard| guard.spec(),
        fake_scope_registrar(&backend),
        HotkeyPlatform::Windows,
    );
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].0, "apps");
    assert!(warnings[0].1.contains("作用域 apps"));
    assert!(warnings[0].1.contains("Alt+F"));
    assert!(new_guards.contains_key("files"));
    assert!(!new_guards.contains_key("apps"));
    let backend = backend.borrow();
    assert_eq!(
        backend.active.get("Alt+F").map(String::as_str),
        Some("files")
    );
    assert_eq!(backend.active.len(), 1);
    assert_eq!(backend.dropped, 0);
}
