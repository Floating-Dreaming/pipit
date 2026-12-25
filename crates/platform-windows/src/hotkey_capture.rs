//! Short-lived local hotkey capture installed only while recording.
//!
//! The capture uses a thread-scoped `WH_KEYBOARD` hook on the UI thread. It
//! never installs a system-wide hook and releases itself on completion or drop.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::null_mut,
};

use pipit_protocol::hotkey::{HotkeyCaptureEvent, HotkeyKey, HotkeyPlatform, HotkeySpec};
use windows_sys::Win32::{
    Foundation::{GetLastError, LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VIRTUAL_KEY, VK_0, VK_9, VK_A, VK_CONTROL, VK_ESCAPE, VK_F1, VK_F12,
            VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_OEM_3, VK_RCONTROL, VK_RMENU,
            VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_Z,
        },
        WindowsAndMessaging::{
            CallNextHookEx, HC_ACTION, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD,
            WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

type Callback = Box<dyn Fn(HotkeyCaptureEvent)>;

struct CaptureState {
    id: u64,
    hook: *mut c_void,
    callback: Option<Callback>,
}

thread_local! {
    static CAPTURE: RefCell<Option<CaptureState>> = const { RefCell::new(None) };
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

enum CaptureDecision {
    Ignore,
    Done(HotkeyCaptureEvent),
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: GetAsyncKeyState accepts only a virtual-key scalar and returns a
    // thread-independent state value without dereferencing pointers.
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    (state as u16 & 0x8000) != 0
}

fn modifiers_down() -> (bool, bool, bool, bool) {
    let ctrl = key_down(VK_CONTROL) || key_down(VK_LCONTROL) || key_down(VK_RCONTROL);
    let alt = key_down(VK_MENU) || key_down(VK_LMENU) || key_down(VK_RMENU);
    let shift = key_down(VK_SHIFT) || key_down(VK_LSHIFT) || key_down(VK_RSHIFT);
    let win = key_down(VK_LWIN) || key_down(VK_RWIN);
    (ctrl, alt, shift, win)
}

fn is_modifier_key(vk: u32) -> bool {
    let vk = vk as u16;
    matches!(
        vk,
        VK_CONTROL
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_MENU
            | VK_LMENU
            | VK_RMENU
            | VK_SHIFT
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LWIN
            | VK_RWIN
    )
}

fn hotkey_key_from_virtual_key(vk: u32) -> Option<HotkeyKey> {
    let vk = u16::try_from(vk).ok()?;
    match vk {
        VK_SPACE => Some(HotkeyKey::Space),
        VK_OEM_3 => Some(HotkeyKey::Backquote),
        VK_A..=VK_Z => char::from_u32(u32::from(vk)).map(HotkeyKey::Letter),
        VK_0..=VK_9 => char::from_u32(u32::from(vk)).map(HotkeyKey::Digit),
        VK_F1..=VK_F12 => Some(HotkeyKey::F((vk - VK_F1 + 1) as u8)),
        _ => None,
    }
}

fn capture_decision(vk: u32, ctrl: bool, alt: bool, shift: bool, win: bool) -> CaptureDecision {
    if vk == u32::from(VK_ESCAPE) {
        return CaptureDecision::Done(HotkeyCaptureEvent::Cancelled);
    }
    if is_modifier_key(vk) {
        return CaptureDecision::Ignore;
    }
    let Some(key) = hotkey_key_from_virtual_key(vk) else {
        return CaptureDecision::Ignore;
    };
    let spec = HotkeySpec::windows(ctrl, alt, shift, win, key);
    if spec.platform() == HotkeyPlatform::Windows && spec.is_valid() {
        CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
    } else {
        CaptureDecision::Ignore
    }
}

fn take_if_id(id: u64) -> Option<CaptureState> {
    CAPTURE.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.as_ref().is_some_and(|current| current.id == id) {
            state.take()
        } else {
            None
        }
    })
}

fn unhook(state: CaptureState) {
    // SAFETY: `state.hook` was returned by SetWindowsHookExW on this thread
    // and is still installed; both operations accept only scalar pointers.
    unsafe {
        let _ = UnhookWindowsHookEx(state.hook);
    }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let message = wparam as u32;
        let key_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let key_up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if (key_down || key_up) && CAPTURE.with(|cell| cell.borrow().is_some()) {
            if key_down && ((lparam as u64) & (1_u64 << 30)) == 0 {
                // For WH_KEYBOARD, wParam is the virtual-key code.
                let vk = wparam as u32;
                let (ctrl, alt, shift, win) = modifiers_down();
                if let CaptureDecision::Done(event) = capture_decision(vk, ctrl, alt, shift, win) {
                    let state = CAPTURE.with(|cell| cell.borrow_mut().take());
                    if let Some(mut state) = state {
                        let callback = state.callback.take();
                        // SAFETY: The hook is still ours and removed before
                        // invoking user callbacks, keeping completion idempotent.
                        unsafe {
                            let _ = UnhookWindowsHookEx(state.hook);
                        }
                        if let Some(callback) = callback {
                            callback(event);
                        }
                    }
                }
            }
            return 1;
        }
    }
    let hook = CAPTURE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map_or(null_mut(), |state| state.hook)
    });
    // SAFETY: Forwarding an unhandled hook message with the caller's scalars.
    unsafe { CallNextHookEx(hook, code, wparam, lparam) }
}

pub fn start(callback: Callback) -> Result<Box<dyn FnOnce()>, String> {
    // Ensure no previous capture remains active on this thread.
    let old = CAPTURE.with(|cell| cell.borrow_mut().take());
    if let Some(old) = old {
        unhook(old);
    }
    let thread_id = unsafe { GetCurrentThreadId() };
    // SAFETY: The hook is scoped to the calling UI thread and the callback
    // lives in the current process; the pointer is owned by the system until
    // UnhookWindowsHookEx.
    let hook =
        unsafe { SetWindowsHookExW(WH_KEYBOARD, Some(keyboard_hook_proc), null_mut(), thread_id) };
    if hook.is_null() {
        // SAFETY: GetLastError reads the calling thread's last Win32 error.
        let error = unsafe { GetLastError() };
        return Err(format!("无法开始录制快捷键（Win32 error {error}）"));
    }
    let id = NEXT_ID.with(|cell| {
        let id = cell.get();
        cell.set(id.wrapping_add(1));
        id
    });
    CAPTURE.with(|cell| {
        *cell.borrow_mut() = Some(CaptureState {
            id,
            hook,
            callback: Some(callback),
        });
    });
    let stop: Box<dyn FnOnce()> = Box::new(move || {
        if let Some(state) = take_if_id(id) {
            unhook(state);
        }
    });
    Ok(stop)
}

#[cfg(test)]
mod tests {
    use super::{CaptureDecision, capture_decision, hotkey_key_from_virtual_key};
    use pipit_protocol::hotkey::{HotkeyCaptureEvent, HotkeyKey, HotkeySpec};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_ESCAPE, VK_F1, VK_F8, VK_F12, VK_OEM_3, VK_SPACE,
    };

    #[test]
    fn virtual_keys_map_to_the_supported_physical_key_set() {
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(VK_SPACE)),
            Some(HotkeyKey::Space)
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(VK_OEM_3)),
            Some(HotkeyKey::Backquote)
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(b'K' as u16)),
            Some(HotkeyKey::Letter('K'))
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(b'5' as u16)),
            Some(HotkeyKey::Digit('5'))
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(VK_F1)),
            Some(HotkeyKey::F(1))
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(VK_F12)),
            Some(HotkeyKey::F(12))
        );
        assert_eq!(
            hotkey_key_from_virtual_key(u32::from(VK_F8)),
            Some(HotkeyKey::F(8))
        );
        assert_eq!(hotkey_key_from_virtual_key(u32::from(VK_ESCAPE)), None);
    }

    #[test]
    fn local_capture_hook_installs_and_releases() {
        let stop = super::start(Box::new(|_| {})).expect("thread-scoped capture hook");
        assert!(super::CAPTURE.with(|cell| cell.borrow().is_some()));
        stop();
        assert!(super::CAPTURE.with(|cell| cell.borrow().is_none()));
    }

    #[test]
    fn capture_decisions_cover_escape_modifiers_and_physical_chords() {
        assert!(matches!(
            capture_decision(u32::from(VK_ESCAPE), true, true, false, true),
            CaptureDecision::Done(HotkeyCaptureEvent::Cancelled)
        ));
        assert!(matches!(
            capture_decision(u32::from(b'K' as u16), false, false, false, false),
            CaptureDecision::Ignore
        ));
        assert!(matches!(
            capture_decision(u32::from(VK_SPACE), false, true, false, false),
            CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
                if spec == HotkeySpec::default_windows()
        ));
        assert!(matches!(
            capture_decision(u32::from(b'K' as u16), false, false, true, true),
            CaptureDecision::Done(HotkeyCaptureEvent::Captured(spec))
                if spec == HotkeySpec::windows(false, false, true, true, HotkeyKey::Letter('K'))
        ));
        assert!(matches!(
            capture_decision(0x7B, false, false, false, false),
            CaptureDecision::Ignore
        ));
    }
}
