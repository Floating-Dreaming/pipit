//! Carbon delivers registered shortcuts through the Cocoa application event loop.
//! Registration and guard destruction must both run on the main thread.
use pipit_platform_api::hotkey::{HotkeyPlatform, HotkeyRegistrationError, classify_macos_error};
use pipit_protocol::hotkey::{
    HotkeyCaptureEvent, HotkeyKey, HotkeyModifiers, HotkeyPlatform as SpecPlatform, HotkeySpec,
    MacOsModifiers,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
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
        // A panic must never unwind across the Carbon C callback boundary.
        let _ = catch_unwind(AssertUnwindSafe(|| callback()));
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
    if !spec.is_valid() || spec.platform() != SpecPlatform::MacOs {
        return Err(HotkeyRegistrationError::Invalid);
    }
    let HotkeyModifiers::MacOs(modifiers) = spec.modifiers else {
        return Err(HotkeyRegistrationError::Invalid);
    };
    let code = keycode(spec.key).ok_or(HotkeyRegistrationError::Invalid)?;
    let mods = (u32::from(modifiers.command) << 8)
        | (u32::from(modifiers.shift) << 9)
        | (u32::from(modifiers.option) << 11)
        | (u32::from(modifiers.control) << 12);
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
        label: spec.canonical(),
    })
}

pub fn register(
    callback: impl Fn() + Send + 'static,
) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    bind(HotkeySpec::default_macos(), Rc::new(callback))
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
        let label = spec.canonical();
        let id = name.clone();
        let cb = callback.clone();
        match bind(spec, Rc::new(move || cb(&id))) {
            Ok(guard) => guards.push(guard),
            Err(error) => warnings.push((name, error.user_message(HotkeyPlatform::MacOs, &label))),
        }
    }
    Ok((GlobalHotkeySet(guards), warnings))
}

type CaptureSink = extern "C" fn(*mut c_void, u32, u32);
unsafe extern "C" {
    fn pipit_hotkey_capture_start(context: *mut c_void, sink: CaptureSink) -> *mut c_void;
    fn pipit_hotkey_capture_stop(handle: *mut c_void);
}

struct CaptureState {
    id: u64,
    handle: *mut c_void,
    callback: Option<Box<dyn Fn(HotkeyCaptureEvent)>>,
}

thread_local! {
    static CAPTURE: RefCell<Option<CaptureState>> = const { RefCell::new(None) };
    static NEXT_CAPTURE_ID: Cell<u64> = const { Cell::new(1) };
}

fn hotkey_key_from_keycode(code: u32) -> Option<HotkeyKey> {
    let key = match code {
        49 => HotkeyKey::Space,
        50 => HotkeyKey::Backquote,
        0 => HotkeyKey::Letter('A'),
        11 => HotkeyKey::Letter('B'),
        8 => HotkeyKey::Letter('C'),
        2 => HotkeyKey::Letter('D'),
        14 => HotkeyKey::Letter('E'),
        3 => HotkeyKey::Letter('F'),
        5 => HotkeyKey::Letter('G'),
        4 => HotkeyKey::Letter('H'),
        34 => HotkeyKey::Letter('I'),
        38 => HotkeyKey::Letter('J'),
        40 => HotkeyKey::Letter('K'),
        37 => HotkeyKey::Letter('L'),
        46 => HotkeyKey::Letter('M'),
        45 => HotkeyKey::Letter('N'),
        31 => HotkeyKey::Letter('O'),
        35 => HotkeyKey::Letter('P'),
        12 => HotkeyKey::Letter('Q'),
        15 => HotkeyKey::Letter('R'),
        1 => HotkeyKey::Letter('S'),
        17 => HotkeyKey::Letter('T'),
        32 => HotkeyKey::Letter('U'),
        9 => HotkeyKey::Letter('V'),
        13 => HotkeyKey::Letter('W'),
        7 => HotkeyKey::Letter('X'),
        16 => HotkeyKey::Letter('Y'),
        6 => HotkeyKey::Letter('Z'),
        29 => HotkeyKey::Digit('0'),
        18 => HotkeyKey::Digit('1'),
        19 => HotkeyKey::Digit('2'),
        20 => HotkeyKey::Digit('3'),
        21 => HotkeyKey::Digit('4'),
        23 => HotkeyKey::Digit('5'),
        22 => HotkeyKey::Digit('6'),
        26 => HotkeyKey::Digit('7'),
        28 => HotkeyKey::Digit('8'),
        25 => HotkeyKey::Digit('9'),
        122 => HotkeyKey::F(1),
        120 => HotkeyKey::F(2),
        99 => HotkeyKey::F(3),
        118 => HotkeyKey::F(4),
        96 => HotkeyKey::F(5),
        97 => HotkeyKey::F(6),
        98 => HotkeyKey::F(7),
        100 => HotkeyKey::F(8),
        101 => HotkeyKey::F(9),
        109 => HotkeyKey::F(10),
        103 => HotkeyKey::F(11),
        111 => HotkeyKey::F(12),
        _ => return None,
    };
    Some(key)
}

enum CaptureDecision {
    Ignore,
    Done(HotkeyCaptureEvent),
}

fn capture_decision(key_code: u32, modifier_bits: u32) -> CaptureDecision {
    if key_code == 53 {
        return CaptureDecision::Done(HotkeyCaptureEvent::Cancelled);
    }
    let Some(key) = hotkey_key_from_keycode(key_code) else {
        return CaptureDecision::Ignore;
    };
    let spec = HotkeySpec {
        modifiers: HotkeyModifiers::MacOs(MacOsModifiers {
            control: modifier_bits & 0b0001 != 0,
            option: modifier_bits & 0b0010 != 0,
            shift: modifier_bits & 0b0100 != 0,
            command: modifier_bits & 0b1000 != 0,
        }),
        key,
    };
    if spec.is_valid() {
        CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
    } else {
        CaptureDecision::Ignore
    }
}

extern "C" fn capture_sink(_context: *mut c_void, key_code: u32, modifier_bits: u32) {
    if let CaptureDecision::Done(event) = capture_decision(key_code, modifier_bits) {
        let state = CAPTURE.with(|cell| cell.borrow_mut().take());
        if let Some(mut state) = state {
            let callback = state.callback.take();
            // SAFETY: `handle` was returned by `pipit_hotkey_capture_start`
            // and the state was removed before releasing it once.
            unsafe {
                pipit_hotkey_capture_stop(state.handle);
            }
            if let Some(callback) = callback {
                // A panic must never unwind across the AppKit monitor callback.
                let _ = catch_unwind(AssertUnwindSafe(|| callback(event)));
            }
        }
    }
}

impl GlobalHotkey {
    /// Starts a short-lived AppKit local key monitor for the settings window.
    /// The monitor is not a global hook and requires no Accessibility or input
    /// monitoring permission.
    pub fn start_local_capture(
        callback: impl Fn(HotkeyCaptureEvent) + 'static,
    ) -> Result<Box<dyn FnOnce()>, String> {
        // SAFETY: pthread_main_np takes no arguments.
        if unsafe { pthread_main_np() } == 0 {
            return Err("必须在主线程开始录制快捷键".to_owned());
        }
        let old = CAPTURE.with(|cell| cell.borrow_mut().take());
        if let Some(old) = old {
            // SAFETY: the old handle was created by the Swift monitor bridge.
            unsafe {
                pipit_hotkey_capture_stop(old.handle);
            }
        }
        // SAFETY: Swift installs an application-local NSEvent monitor only; a
        // null context is accepted and unused by the Rust sink.
        let handle = unsafe { pipit_hotkey_capture_start(null_mut(), capture_sink) };
        if handle.is_null() {
            return Err("无法开始录制快捷键".to_owned());
        }
        let id = NEXT_CAPTURE_ID.with(|cell| {
            let id = cell.get();
            cell.set(id.wrapping_add(1));
            id
        });
        CAPTURE.with(|cell| {
            *cell.borrow_mut() = Some(CaptureState {
                id,
                handle,
                callback: Some(Box::new(callback)),
            });
        });
        let stop: Box<dyn FnOnce()> = Box::new(move || {
            let state = CAPTURE.with(|cell| {
                let mut current = cell.borrow_mut();
                if current.as_ref().is_some_and(|state| state.id == id) {
                    current.take()
                } else {
                    None
                }
            });
            if let Some(state) = state {
                // SAFETY: releases the matching Swift monitor handle once.
                unsafe {
                    pipit_hotkey_capture_stop(state.handle);
                }
            }
        });
        Ok(stop)
    }
}

#[test]
fn mac_virtual_keys() {
    assert_eq!(keycode(HotkeyKey::Space), Some(49));
    assert_eq!(keycode(HotkeyKey::Letter('K')), Some(40));
    assert_eq!(keycode(HotkeyKey::F(0)), None);
    assert_eq!(hotkey_key_from_keycode(49), Some(HotkeyKey::Space));
    assert_eq!(hotkey_key_from_keycode(40), Some(HotkeyKey::Letter('K')));
    assert_eq!(hotkey_key_from_keycode(53), None);
    assert!(matches!(
        capture_decision(53, 0),
        CaptureDecision::Done(HotkeyCaptureEvent::Cancelled)
    ));
    assert!(matches!(
        capture_decision(49, 0b1000),
        CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
            if spec == HotkeySpec::macos(false, false, false, true, HotkeyKey::Space)
    ));
    assert!(matches!(
        capture_decision(40, 0b0000),
        CaptureDecision::Ignore
    ));
    assert!(matches!(
        capture_decision(40, 0b1001),
        CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
            if spec.canonical() == "Control+Command+K"
                && spec.platform() == SpecPlatform::MacOs
    ));
}
