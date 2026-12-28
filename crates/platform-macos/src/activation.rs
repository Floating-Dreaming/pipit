//! AppKit activation/reopen bridge.
//!
//! winit's macOS delegate does not implement `applicationShouldHandleReopen`,
//! so a hidden launcher cannot be restored by clicking the Dock icon or by
//! opening the `.app` again. The Swift bridge observes
//! `NSApplication.didBecomeActiveNotification` and the reopen Apple event, and
//! forwards both to a single callback. The callback is posted to the launcher
//! event loop by the caller, never run inside AppKit directly.

use std::{ffi::c_void, panic::AssertUnwindSafe};

type Sink = extern "C" fn(*mut c_void);

unsafe extern "C" {
    fn pipit_activation_observe(context: *mut c_void, sink: Sink) -> *mut c_void;
    fn pipit_activation_unobserve(handle: *mut c_void);
}

type Callback = Box<dyn Fn() + Send>;

/// Keeps the AppKit observers installed until dropped. Must be dropped on the
/// main thread; the launcher stores it alongside the window state.
pub struct ActivationObserver {
    handle: *mut c_void,
    _context: Box<Callback>,
}

/// Installs the activation/reopen observer and invokes `callback` for every
/// activation or reopen event until the returned guard is dropped.
pub fn observe(callback: impl Fn() + Send + 'static) -> Result<ActivationObserver, String> {
    let mut context: Box<Callback> = Box::new(Box::new(callback));
    // SAFETY: The callback allocation stays at a stable address until the
    // returned guard is dropped, and the guard is dropped on the main thread.
    // The Swift side checks Thread.isMainThread and returns null otherwise.
    let handle = unsafe { pipit_activation_observe((&raw mut *context).cast(), on_activate) };
    if handle.is_null() {
        return Err("必须在主线程注册应用激活监听".to_owned());
    }
    Ok(ActivationObserver {
        handle,
        _context: context,
    })
}

extern "C" fn on_activate(context: *mut c_void) {
    // SAFETY: AppKit invokes this on the main thread while the observer guard
    // owns the boxed callback. A panic must not unwind across the C boundary.
    let callback = unsafe { &*context.cast::<Callback>() };
    let _ = std::panic::catch_unwind(AssertUnwindSafe(callback));
}

impl Drop for ActivationObserver {
    fn drop(&mut self) {
        // SAFETY: `handle` was returned by pipit_activation_observe and is
        // released exactly once. The callback allocation is dropped after this
        // method completes, once Swift no longer references it.
        unsafe {
            pipit_activation_unobserve(self.handle);
        }
    }
}
