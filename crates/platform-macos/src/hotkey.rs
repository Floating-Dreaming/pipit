//! Carbon delivers registered shortcuts through the Cocoa application event loop.
//! Registration and guard destruction must both run on the main thread.
use super::{HotkeyKey, HotkeySpec};
use pipit_platform_api::hotkey::{
    HotkeyPlatform, HotkeyRegistrationError, classify_macos_error, format_hotkey,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    ptr::null_mut,
    rc::Rc,
};

type Handle = *mut c_void;
type Callback = Rc<dyn Fn()>;
const SIGNATURE: u32 = u32::from_be_bytes(*b"Pipt");
const NOT_HANDLED: i32 = -9874;

#[repr(C)]
#[derive(Default)]
struct HotkeyId {
    signature: u32,
    id: u32,
}
#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Handle;
    fn InstallEventHandler(
        target: Handle,
        handler: extern "C" fn(Handle, Handle, Handle) -> i32,
        count: usize,
        events: *const EventType,
        data: Handle,
        result: *mut Handle,
    ) -> i32;
    fn GetEventParameter(
        event: Handle,
        name: u32,
        kind: u32,
        actual: *mut u32,
        len: usize,
        size: *mut usize,
        data: Handle,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotkeyId,
        target: Handle,
        options: u32,
        result: *mut Handle,
    ) -> i32;
    fn UnregisterEventHotKey(key: Handle) -> i32;
    fn pthread_main_np() -> i32;
}

thread_local! {
    static CALLBACKS: RefCell<HashMap<u32, Callback>> = RefCell::default();
    static NEXT: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn pressed(_: Handle, event: Handle, _: Handle) -> i32 {
    let mut key = HotkeyId::default();
    // SAFETY: The event is live for the duration of the Carbon callback. The
    // direct object for a hotkey press is an EventHotKeyID (two UInt32 fields).
    let status = unsafe {
        GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            null_mut(),
            size_of::<HotkeyId>(),
            null_mut(),
            (&raw mut key).cast(),
        )
    };
    if status != 0 || key.signature != SIGNATURE {
        return NOT_HANDLED;
    }
    if let Some(callback) = CALLBACKS.with(|map| map.borrow().get(&key.id).cloned()) {
        callback();
        return 0;
    }
    NOT_HANDLED
}

fn keycode(key: HotkeyKey) -> Option<u32> {
    // HIToolbox/Events.h virtual key positions, US ANSI layout.
    match key {
        HotkeyKey::Space => Some(49),
        HotkeyKey::Backquote => Some(50),
        HotkeyKey::F(n @ 1..=12) => {
            Some([122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111][n as usize - 1])
        }
        HotkeyKey::Letter(c) if c.is_ascii_alphabetic() => Some(
            [
                0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13,
                7, 16, 6,
            ][c.to_ascii_uppercase() as usize - 'A' as usize],
        ),
        HotkeyKey::Digit(c) if c.is_ascii_digit() => {
            Some([29, 18, 19, 20, 21, 23, 22, 26, 28, 25][c as usize - '0' as usize])
        }
        _ => None,
    }
}

pub struct GlobalHotkey {
    handle: Handle,
    id: u32,
    spec: HotkeySpec,
    label: String,
}
impl GlobalHotkey {
    pub fn spec(&self) -> HotkeySpec {
        self.spec
    }
    pub fn shortcut(&self) -> &str {
        &self.label
    }
}
impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        // SAFETY: This non-Send guard uniquely owns the registration.
        unsafe {
            UnregisterEventHotKey(self.handle);
        }
        CALLBACKS.with(|map| map.borrow_mut().remove(&self.id));
    }
}

fn bind(spec: HotkeySpec, callback: Callback) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    // SAFETY: pthread_main_np takes no arguments and can be called from any thread.
    if unsafe { pthread_main_np() } == 0 {
        return Err(HotkeyRegistrationError::backend("必须在主线程注册快捷键"));
    }
    if !spec.is_valid() {
        return Err(HotkeyRegistrationError::Invalid);
    }
    let code = keycode(spec.key).ok_or(HotkeyRegistrationError::Invalid)?;
    let mods = (u32::from(spec.meta) << 8)
        | (u32::from(spec.shift) << 9)
        | (u32::from(spec.alt) << 11)
        | (u32::from(spec.ctrl) << 12);
    let id = NEXT
        .get()
        .checked_add(1)
        .ok_or_else(|| HotkeyRegistrationError::backend("快捷键 ID 已耗尽"))?;
    let mut handle = null_mut();
    // SAFETY: Install one process-lifetime handler with no borrowed context.
    // Carbon copies the event list and writes the registration handle on success.
    unsafe {
        let target = GetApplicationEventTarget();
        if id == 1 {
            let ty = EventType {
                class: u32::from_be_bytes(*b"keyb"),
                kind: 5,
            };
            let status = InstallEventHandler(target, pressed, 1, &ty, null_mut(), null_mut());
            if status != 0 {
                return Err(HotkeyRegistrationError::backend(format!(
                    "InstallEventHandler: {status}"
                )));
            }
        }
        NEXT.set(id);
        let status = RegisterEventHotKey(
            code,
            mods,
            HotkeyId {
                signature: SIGNATURE,
                id,
            },
            target,
            0,
            &mut handle,
        );
        if status != 0 {
            return Err(classify_macos_error(status));
        }
    }
    CALLBACKS.with(|map| map.borrow_mut().insert(id, callback));
    Ok(GlobalHotkey {
        handle,
        id,
        spec,
        label: format_hotkey(
            HotkeyPlatform::MacOs,
            spec.ctrl,
            spec.alt,
            spec.shift,
            spec.meta,
            &spec.key.label(),
        ),
    })
}

pub fn register(
    callback: impl Fn() + Send + 'static,
) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    bind(HotkeySpec::default_alt_space(), Rc::new(callback))
}

pub fn register_spec(
    spec: HotkeySpec,
    callback: impl Fn() + Send + 'static,
) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    bind(spec, Rc::new(callback))
}

pub struct GlobalHotkeySet(Vec<GlobalHotkey>);
impl GlobalHotkeySet {
    pub fn count(&self) -> usize {
        self.0.len()
    }
}
type BindingResult = (GlobalHotkeySet, Vec<(String, String)>);
pub fn register_bindings(
    bindings: Vec<(String, HotkeySpec)>,
    callback: impl Fn(&str) + Send + 'static,
) -> Result<BindingResult, HotkeyRegistrationError> {
    let callback = Rc::new(callback);
    let mut guards = Vec::new();
    let mut warnings = Vec::new();
    for (name, spec) in bindings {
        if guards.len() >= 16 {
            warnings.push((name, "最多 16 个作用域快捷键".into()));
            continue;
        }
        let label = format_hotkey(
            HotkeyPlatform::MacOs,
            spec.ctrl,
            spec.alt,
            spec.shift,
            spec.meta,
            &spec.key.label(),
        );
        let id = name.clone();
        let cb = callback.clone();
        match bind(spec, Rc::new(move || cb(&id))) {
            Ok(guard) => guards.push(guard),
            Err(error) => warnings.push((name, error.user_message(HotkeyPlatform::MacOs, &label))),
        }
    }
    Ok((GlobalHotkeySet(guards), warnings))
}

#[test]
fn mac_virtual_keys() {
    assert_eq!(keycode(HotkeyKey::Space), Some(49));
    assert_eq!(keycode(HotkeyKey::Letter('K')), Some(40));
    assert_eq!(keycode(HotkeyKey::F(0)), None);
}
