//! Windows platform services for Pipit.
//!
//! This crate owns Win32 interactions so the launcher and UI can call a small,
//! safe interface without spreading platform handles through the rest of the
//! application. Other operating systems use their own adapter crate.
pub mod apps;
pub mod autostart;
pub mod clipboard;
pub mod clipboard_image;
pub mod clipboard_store;
pub mod dpapi;
pub mod http;
pub mod icons;
pub mod instance;
pub mod local_time;
pub mod notify;
pub mod windows_shell;

pub use autostart::{is_auto_start_enabled, set_auto_start_enabled};
pub use http::{send_http_get_follow_redirects, send_http_request};
pub use local_time::local_utc_offset_minutes;
pub use notify::show_notification;
pub use pipit_platform_api::hotkey::HotkeyRegistrationError;
pub use pipit_protocol::hotkey::{HotkeyKey, HotkeySpec};

#[cfg(windows)]
fn hotkey_virtual_key(key: HotkeyKey) -> Option<u32> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_F1, VK_OEM_3, VK_SPACE};
    match key {
        HotkeyKey::Space => Some(u32::from(VK_SPACE)),
        HotkeyKey::Backquote => Some(u32::from(VK_OEM_3)),
        HotkeyKey::Letter(ch) if ch.is_ascii_alphabetic() => {
            Some(u32::from(ch.to_ascii_uppercase() as u8))
        }
        HotkeyKey::Digit(ch) if ch.is_ascii_digit() => Some(u32::from(ch as u8)),
        HotkeyKey::F(num) if (1..=12).contains(&num) => Some(u32::from(VK_F1) + u32::from(num - 1)),
        _ => None,
    }
}

#[cfg(windows)]
fn hotkey_modifiers(spec: HotkeySpec) -> Option<u32> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    let pipit_protocol::hotkey::HotkeyModifiers::Windows(modifiers) = spec.modifiers else {
        return None;
    };
    if !spec.is_valid() {
        return None;
    }
    let mut flags = MOD_NOREPEAT;
    if modifiers.alt {
        flags |= MOD_ALT;
    }
    if modifiers.ctrl {
        flags |= MOD_CONTROL;
    }
    if modifiers.shift {
        flags |= MOD_SHIFT;
    }
    if modifiers.win {
        flags |= MOD_WIN;
    }
    Some(flags)
}

#[cfg(windows)]
pub mod hotkey_capture;

#[cfg(windows)]
mod windows {
    use std::{
        ptr::{null, null_mut},
        sync::mpsc::{self, SyncSender},
        thread::{self, JoinHandle},
    };

    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    use windows_sys::Win32::{
        Foundation::{GetLastError, HWND, LPARAM},
        Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND, DwmSetWindowAttribute,
        },
        System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                BringWindowToTop, EnumWindows, GetClassNameW, GetMessageW,
                GetWindowThreadProcessId, IDYES, IsWindow, IsWindowVisible, MB_ICONQUESTION,
                MB_YESNO, MSG, MessageBoxW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SW_SHOW,
                SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, WM_HOTKEY, WM_QUIT,
            },
        },
    };

    use super::HotkeySpec;
    use pipit_platform_api::hotkey::{
        HotkeyPlatform, HotkeyRegistrationError, classify_windows_error,
    };

    const HOTKEY_ID: i32 = 0x4D30;
    const HOTKEY_ID_AS_WPARAM: usize = 0x4D30;
    const HOTKEY_THREAD_NAME: &str = "pipit-global-hotkey";
    const SCOPE_HOTKEY_ID_BASE: i32 = 0x4D31;
    const MAX_SCOPE_HOTKEYS: usize = 16;
    const SCOPE_HOTKEY_THREAD_NAME: &str = "pipit-scope-hotkeys";

    /// An active system-wide hotkey and the message-loop thread that owns it.
    ///
    /// Dropping the value asks the worker thread to quit and waits for it to
    /// unregister the hotkey. The callback runs on the hotkey thread and should
    /// only hand work to the UI or kernel rather than block.
    pub struct GlobalHotkey {
        worker: Option<JoinHandle<()>>,
        thread_id: u32,
        shortcut: String,
        spec: HotkeySpec,
    }

    impl GlobalHotkey {
        /// Returns the shortcut that was actually registered.
        pub fn shortcut(&self) -> &str {
            &self.shortcut
        }

        /// Returns the parsed specification that was registered.
        pub fn spec(&self) -> HotkeySpec {
            self.spec
        }
    }

    impl Drop for GlobalHotkey {
        fn drop(&mut self) {
            // SAFETY: `thread_id` is the live worker thread's Win32 thread ID.
            // PostThreadMessageW takes only scalar values and never dereferences
            // pointers. A failed post means the worker has already left its loop.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }

            // A callback can drop an externally shared handle to this hotkey.
            // Joining from the worker itself would deadlock, so let its handle
            // detach and allow the worker to unregister when it exits.
            if current_thread_id() == self.thread_id {
                return;
            }

            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    struct RegisteredHotkey {
        thread_id: u32,
        shortcut: String,
        spec: HotkeySpec,
    }

    /// Registers the explicit default hotkey without automatic fallback.
    ///
    /// Returns only after the worker thread owns a registered hotkey and a
    /// message queue that can accept `WM_QUIT`.
    pub fn register<F>(callback: F) -> Result<GlobalHotkey, HotkeyRegistrationError>
    where
        F: Fn() + Send + 'static,
    {
        register_spec(HotkeySpec::default_alt_space(), callback)
    }

    /// Registers a specific global hotkey chord without falling back.
    pub fn register_spec<F>(
        spec: HotkeySpec,
        callback: F,
    ) -> Result<GlobalHotkey, HotkeyRegistrationError>
    where
        F: Fn() + Send + 'static,
    {
        if !spec.is_valid()
            || spec.platform() != pipit_protocol::hotkey::HotkeyPlatform::Windows
            || super::hotkey_virtual_key(spec.key).is_none()
            || super::hotkey_modifiers(spec).is_none()
        {
            return Err(HotkeyRegistrationError::Invalid);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name(HOTKEY_THREAD_NAME.to_owned())
            .spawn(move || hotkey_thread(spec, callback, sender))
            .map_err(|error| {
                HotkeyRegistrationError::backend(format!(
                    "failed to start global hotkey thread: {error}"
                ))
            })?;

        match receiver.recv() {
            Ok(Ok(registration)) => Ok(GlobalHotkey {
                worker: Some(worker),
                thread_id: registration.thread_id,
                shortcut: registration.shortcut,
                spec: registration.spec,
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = worker.join();
                Err(HotkeyRegistrationError::backend(format!(
                    "global hotkey thread stopped before reporting registration: {error}"
                )))
            }
        }
    }

    fn hotkey_thread<F>(
        spec: HotkeySpec,
        callback: F,
        sender: SyncSender<Result<RegisteredHotkey, HotkeyRegistrationError>>,
    ) where
        F: Fn() + 'static,
    {
        if let Err(error) = register_spec_native(spec) {
            let _ = sender.send(Err(error));
            return;
        }

        let _registration = HotkeyRegistrationGuard;

        // RegisterHotKey targets this thread when no window is supplied. Create
        // its message queue before publishing success so an immediate Drop can
        // reliably post WM_QUIT. This is a one-time setup, not a polling loop.
        let mut message = MSG::default();
        // SAFETY: `message` is a live, properly aligned MSG buffer. A null HWND
        // with PM_NOREMOVE inspects no window and leaves any message queued.
        unsafe {
            let _ = PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_NOREMOVE);
        }

        let registration = RegisteredHotkey {
            thread_id: current_thread_id(),
            shortcut: spec.canonical(),
            spec,
        };
        if sender.send(Ok(registration)).is_err() {
            return;
        }

        run_message_loop(callback);
    }

    fn run_message_loop<F>(callback: F)
    where
        F: Fn(),
    {
        let mut message = MSG::default();
        loop {
            // SAFETY: `message` points to a live, aligned MSG value. Null filters
            // retrieve messages for the current thread, and GetMessageW blocks
            // until a message, WM_QUIT, or an error occurs.
            let result = unsafe { GetMessageW(&raw mut message, null_mut(), 0, 0) };

            if result == 0 || result == -1 {
                break;
            }
            if is_hotkey_message(message.message, message.wParam) {
                callback();
            }
        }
    }

    fn register_spec_native(spec: HotkeySpec) -> Result<(), HotkeyRegistrationError> {
        register_spec_native_id(HOTKEY_ID, spec)
    }

    fn register_spec_native_id(id: i32, spec: HotkeySpec) -> Result<(), HotkeyRegistrationError> {
        let Some(virtual_key) = super::hotkey_virtual_key(spec.key) else {
            return Err(HotkeyRegistrationError::Invalid);
        };
        let Some(modifiers) = super::hotkey_modifiers(spec) else {
            return Err(HotkeyRegistrationError::Invalid);
        };
        // SAFETY: A null HWND associates the hotkey with the calling thread.
        // RegisterHotKey validates the ID, modifier flags, and virtual-key code;
        // all are passed by value.
        let registered = unsafe { RegisterHotKey(null_mut(), id, modifiers, virtual_key) };
        if registered == 0 {
            Err(classify_windows_error(last_windows_error()))
        } else {
            Ok(())
        }
    }

    fn scope_hotkey_id(index: usize) -> Option<i32> {
        if index < MAX_SCOPE_HOTKEYS {
            Some(SCOPE_HOTKEY_ID_BASE + index as i32)
        } else {
            None
        }
    }

    fn lookup_binding_id(
        message: u32,
        wparam: usize,
        registered: &[(i32, String)],
    ) -> Option<&str> {
        if message != WM_HOTKEY {
            return None;
        }
        registered
            .iter()
            .find(|(id, _)| usize::try_from(*id).ok() == Some(wparam))
            .map(|(_, binding_id)| binding_id.as_str())
    }

    /// A set of up to 16 system-wide scope hotkeys owned by a single
    /// event-driven Win32 message-loop thread.
    pub struct GlobalHotkeySet {
        worker: Option<JoinHandle<()>>,
        thread_id: u32,
        count: usize,
    }

    impl GlobalHotkeySet {
        /// Returns the number of actively registered bindings.
        pub fn count(&self) -> usize {
            self.count
        }
    }

    impl Drop for GlobalHotkeySet {
        fn drop(&mut self) {
            if self.thread_id != 0 {
                // SAFETY: `thread_id` belongs to our live worker thread.
                unsafe {
                    let _ = PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
                if current_thread_id() == self.thread_id {
                    return;
                }
            }
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    struct HotkeySetGuard {
        ids: Vec<i32>,
    }

    impl Drop for HotkeySetGuard {
        fn drop(&mut self) {
            for &id in &self.ids {
                // SAFETY: Runs on the worker thread that registered each `id`.
                unsafe {
                    let _ = UnregisterHotKey(null_mut(), id);
                }
            }
        }
    }

    struct RegisteredHotkeySet {
        thread_id: u32,
        count: usize,
        warnings: Vec<(String, String)>,
    }

    /// Registers up to 16 named global hotkey bindings on a single
    /// event-driven thread. Individual registration failures are returned as
    /// warnings without aborting valid bindings.
    pub fn register_bindings<F>(
        bindings: Vec<(String, HotkeySpec)>,
        callback: F,
    ) -> Result<(GlobalHotkeySet, Vec<(String, String)>), HotkeyRegistrationError>
    where
        F: Fn(&str) + Send + 'static,
    {
        if bindings.is_empty() {
            return Ok((
                GlobalHotkeySet {
                    worker: None,
                    thread_id: 0,
                    count: 0,
                },
                Vec::new(),
            ));
        }

        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name(SCOPE_HOTKEY_THREAD_NAME.to_owned())
            .spawn(move || hotkey_set_thread(bindings, callback, sender))
            .map_err(|error| {
                HotkeyRegistrationError::backend(format!(
                    "failed to start scope hotkey thread: {error}"
                ))
            })?;

        match receiver.recv() {
            Ok(registration) => {
                if registration.count == 0 {
                    let _ = worker.join();
                    return Ok((
                        GlobalHotkeySet {
                            worker: None,
                            thread_id: 0,
                            count: 0,
                        },
                        registration.warnings,
                    ));
                }
                Ok((
                    GlobalHotkeySet {
                        worker: Some(worker),
                        thread_id: registration.thread_id,
                        count: registration.count,
                    },
                    registration.warnings,
                ))
            }
            Err(error) => {
                let _ = worker.join();
                Err(HotkeyRegistrationError::backend(format!(
                    "scope hotkey thread stopped before reporting registration: {error}"
                )))
            }
        }
    }

    fn hotkey_set_thread<F>(
        bindings: Vec<(String, HotkeySpec)>,
        callback: F,
        sender: SyncSender<RegisteredHotkeySet>,
    ) where
        F: Fn(&str) + 'static,
    {
        let mut registered: Vec<(i32, String)> = Vec::new();
        let mut warnings: Vec<(String, String)> = Vec::new();

        for (binding_id, spec) in bindings {
            let label = spec.canonical();
            if !spec.is_valid() {
                warnings.push((
                    binding_id,
                    HotkeyRegistrationError::Invalid.user_message(HotkeyPlatform::Windows, &label),
                ));
                continue;
            }
            let Some(native_id) = scope_hotkey_id(registered.len()) else {
                warnings.push((
                    binding_id,
                    format!("作用域快捷键数量超过上限（最多 {MAX_SCOPE_HOTKEYS} 个）"),
                ));
                continue;
            };
            match register_spec_native_id(native_id, spec) {
                Ok(()) => registered.push((native_id, binding_id)),
                Err(error) => warnings.push((
                    binding_id,
                    error.user_message(HotkeyPlatform::Windows, &label),
                )),
            }
        }

        if registered.is_empty() {
            let _ = sender.send(RegisteredHotkeySet {
                thread_id: 0,
                count: 0,
                warnings,
            });
            return;
        }

        let _guard = HotkeySetGuard {
            ids: registered.iter().map(|(id, _)| *id).collect(),
        };

        let mut message = MSG::default();
        // SAFETY: Initialize the thread message queue once before signaling ready.
        unsafe {
            let _ = PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_NOREMOVE);
        }

        let count = registered.len();
        if sender
            .send(RegisteredHotkeySet {
                thread_id: current_thread_id(),
                count,
                warnings,
            })
            .is_err()
        {
            return;
        }

        let mut message = MSG::default();
        loop {
            // SAFETY: Blocks on the calling thread's message queue with zero polling.
            let result = unsafe { GetMessageW(&raw mut message, null_mut(), 0, 0) };
            if result == 0 || result == -1 {
                break;
            }
            if let Some(binding_id) =
                lookup_binding_id(message.message, message.wParam, &registered)
            {
                callback(binding_id);
            }
        }
    }

    /// Unregisters on the thread that called `RegisterHotKey`.
    struct HotkeyRegistrationGuard;

    impl Drop for HotkeyRegistrationGuard {
        fn drop(&mut self) {
            // SAFETY: The guard lives on the worker thread after its matching
            // RegisterHotKey call succeeded. A null HWND addresses the hotkey
            // associated with this current thread; failure has no unsafe effect.
            unsafe {
                let _ = UnregisterHotKey(null_mut(), HOTKEY_ID);
            }
        }
    }

    fn is_hotkey_message(message: u32, wparam: usize) -> bool {
        message == WM_HOTKEY && wparam == HOTKEY_ID_AS_WPARAM
    }

    fn current_thread_id() -> u32 {
        // SAFETY: GetCurrentThreadId has no preconditions and returns a scalar
        // identifier for the calling thread.
        unsafe { GetCurrentThreadId() }
    }

    fn last_windows_error() -> u32 {
        // SAFETY: GetLastError has no preconditions and reads thread-local state.
        // Callers invoke this immediately after the failed Win32 API call.
        unsafe { GetLastError() }
    }

    /// Disables Windows 11 DWM rounded corners and outer border stroke so a
    /// transparent, custom-drawn frameless window never shows a white/light rim.
    pub fn configure_frameless_window(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        let window = hwnd as HWND;
        // SAFETY: IsWindow checks handle validity without dereferencing caller memory.
        if unsafe { IsWindow(window) } == 0 {
            return;
        }
        let corner_preference: u32 = DWMWCP_DONOTROUND as u32;
        let border_color: u32 = DWMWA_COLOR_NONE;
        // SAFETY: `window` was validated by IsWindow above; both attribute values
        // are live stack scalars matching the documented 4-byte size for
        // DWMWA_WINDOW_CORNER_PREFERENCE and DWMWA_BORDER_COLOR. On older OS
        // builds DwmSetWindowAttribute safely returns an error HRESULT which we ignore.
        unsafe {
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const corner_preference).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_BORDER_COLOR as u32,
                (&raw const border_color).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    /// Reads Windows app theme preference from HKCU Personalize registry key.
    /// Returns `true` for light mode, `false` for dark mode (or when unavailable).
    pub fn system_uses_light_theme() -> bool {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
        };
        let subkey = wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let value = wide_null("AppsUseLightTheme");
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: Both key/value strings are NUL-terminated UTF-16 buffers, `data` is
        // a live aligned u32, and `size` holds its byte size. RRF_RT_REG_DWORD restricts
        // the write to a single DWORD.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut data).cast(),
                &raw mut size,
            )
        };
        status == 0 && data != 0
    }

    /// Opens the native Windows file picker filtered to `.pipitpkg` plugin packages.
    pub fn pick_pipitpkg_file() -> Option<std::path::PathBuf> {
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        };
        let mut file_buf = vec![0u16; 1024];
        let filter: Vec<u16> = "Pipit 插件包 (*.pipitpkg)\0*.pipitpkg\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title = wide_null("选择 Pipit 插件包 (.pipitpkg)");
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            lpstrFilter: filter.as_ptr(),
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: title.as_ptr(),
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..OPENFILENAMEW::default()
        };
        // SAFETY: All pointers in OPENFILENAMEW refer to live buffers that outlive the
        // synchronous GetOpenFileNameW call, and lStructSize matches OPENFILENAMEW.
        let ok = unsafe { GetOpenFileNameW(&raw mut ofn) };
        if ok == 0 {
            return None;
        }
        let end = file_buf
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..end]);
        (!path.is_empty()).then(|| std::path::PathBuf::from(path))
    }

    /// Opens the native Windows file picker for a plain text file.
    pub fn pick_text_file(title: &str) -> Option<std::path::PathBuf> {
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        };
        let mut file_buf = vec![0u16; 1024];
        let filter: Vec<u16> = "文本与代码文件 (*.txt;*.md;*.json;*.rs;*.py;*.js;*.ts;*.toml;*.log)\0*.txt;*.md;*.json;*.rs;*.py;*.js;*.ts;*.toml;*.log\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title = wide_null(title);
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            lpstrFilter: filter.as_ptr(),
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: title.as_ptr(),
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..OPENFILENAMEW::default()
        };
        // SAFETY: All pointers in OPENFILENAMEW refer to live buffers that outlive the
        // synchronous GetOpenFileNameW call, and lStructSize matches OPENFILENAMEW.
        let ok = unsafe { GetOpenFileNameW(&raw mut ofn) };
        if ok == 0 {
            return None;
        }
        let end = file_buf
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..end]);
        (!path.is_empty()).then(|| std::path::PathBuf::from(path))
    }

    /// Best-effort foreground activation for a Win32 window handle.
    pub fn activate_window(hwnd: isize) {
        if hwnd == 0 {
            return;
        }

        let window = hwnd as HWND;
        // SAFETY: IsWindow accepts a handle value and returns zero for invalid
        // handles without dereferencing caller memory.
        if unsafe { IsWindow(window) } == 0 {
            return;
        }

        // SAFETY: The non-null value was recognized as a window handle above.
        // These USER APIs accept the HWND by value and report failure rather
        // than exposing raw memory to Rust. The window may still disappear due
        // to a normal cross-thread race, so activation remains best-effort.
        unsafe {
            let _ = ShowWindow(window, SW_SHOW);
            let _ = BringWindowToTop(window);
            let _ = SetForegroundWindow(window);
        }
    }

    /// Opens a trusted Windows Settings URI through `ShellExecuteW`.
    ///
    /// Only the `ms-settings:` scheme is accepted. No shell command line is
    /// constructed, and `lpParameters` is always null.
    pub fn shell_open(target: &str) -> Result<(), String> {
        if !is_ms_settings_target(target) {
            return Err("shell_open only accepts targets with the ms-settings: scheme".to_owned());
        }
        if target.as_bytes().contains(&0) {
            return Err("ms-settings target contains an embedded NUL".to_owned());
        }

        let operation = wide_null("open");
        let file = wide_null(target);

        // SAFETY: Both UTF-16 buffers are live and NUL-terminated for this call.
        // Optional parameters and directory pointers are null, and the HWND is
        // intentionally null because Settings opens as a separate top-level UI.
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        let error_code = result as usize;
        if error_code <= 32 {
            Err(format!(
                "ShellExecuteW failed to open ms-settings target (code {error_code})"
            ))
        } else {
            Ok(())
        }
    }

    /// Finds the visible launcher window of this process so native dialogs can
    /// be owned by it (owned dialogs reliably stay above the launcher and are
    /// activated together with it, without forcing MB_TOPMOST).
    fn owner_window_for_current_process() -> HWND {
        struct Search {
            pid: u32,
            hwnd: HWND,
        }
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
            // SAFETY: `lparam` is the live `&mut Search` passed by the caller.
            let search = unsafe { &mut *(lparam as *mut Search) };
            let mut pid = 0u32;
            // SAFETY: `hwnd` comes from EnumWindows; the out-pointer is valid.
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            // SAFETY: `hwnd` is a live top-level window handle.
            if pid != search.pid || unsafe { IsWindowVisible(hwnd) } == 0 {
                return 1;
            }
            let mut class = [0u16; 32];
            // SAFETY: `class` is a writable buffer of `class.len()` UTF-16 units.
            let len = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
            let len = usize::try_from(len.max(0)).unwrap_or(0).min(class.len());
            if String::from_utf16_lossy(&class[..len]) == "Window Class" {
                search.hwnd = hwnd;
                return 0;
            }
            1
        }
        let mut search = Search {
            // SAFETY: GetCurrentProcessId takes no arguments and always succeeds.
            pid: unsafe { GetCurrentProcessId() },
            hwnd: null_mut(),
        };
        // SAFETY: the callback only reads the live `search` pointer during this call.
        unsafe {
            EnumWindows(Some(visit), &mut search as *mut Search as LPARAM);
        }
        search.hwnd
    }

    pub(super) fn confirm_message(title: &str, message: &str) -> bool {
        let title = wide_null(title);
        let message = wide_null(message);
        let owner = owner_window_for_current_process();
        // SAFETY: Both UTF-16 buffers are live and NUL-terminated. `owner` is
        // either this process's live launcher window or null (desktop-owned).
        // No MB_TOPMOST / MB_SETFOREGROUND: the dialog is owned by the launcher
        // so it stays above it without fighting the foreground lock.
        unsafe {
            MessageBoxW(
                owner,
                message.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }

    fn is_ms_settings_target(target: &str) -> bool {
        const SCHEME: &[u8] = b"ms-settings:";
        target
            .as_bytes()
            .get(..SCHEME.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(SCHEME))
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[cfg(test)]
    mod tests {
        use super::super::{HotkeyKey, HotkeySpec};
        use super::*;
        use pipit_platform_api::hotkey::format_windows_hotkey;
        use pipit_protocol::hotkey::HotkeyPlatform as SpecPlatform;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_F8, VK_OEM_3, VK_SPACE,
        };

        #[test]
        fn hotkey_formatting_uses_windows_modifier_names() {
            assert_eq!(
                HotkeySpec::default_for(SpecPlatform::Windows).canonical(),
                "Alt+Space"
            );
            assert_eq!(
                format_windows_hotkey(false, true, false, false, &HotkeyKey::Space.label()),
                "Alt+Space"
            );
            assert_eq!(
                format_windows_hotkey(true, true, true, true, &HotkeyKey::Letter('F').label()),
                "Ctrl+Alt+Shift+Win+F"
            );
        }

        #[test]
        fn modifier_masks_and_virtual_keys_match_win32_constants() {
            let alt_space = HotkeySpec::default_for(SpecPlatform::Windows);
            assert_eq!(
                super::super::hotkey_modifiers(alt_space),
                Some(MOD_ALT | MOD_NOREPEAT)
            );
            assert_eq!(
                super::super::hotkey_virtual_key(alt_space.key),
                Some(u32::from(VK_SPACE))
            );

            let ctrl_alt_space =
                HotkeySpec::parse(SpecPlatform::Windows, "Ctrl+Alt+Space").unwrap();
            assert_eq!(
                super::super::hotkey_modifiers(ctrl_alt_space),
                Some(MOD_CONTROL | MOD_ALT | MOD_NOREPEAT)
            );

            let custom =
                HotkeySpec::parse(SpecPlatform::Windows, "ctrl + shift + win + F8").unwrap();
            assert_eq!(custom.canonical(), "Ctrl+Shift+Win+F8");
            assert_eq!(
                super::super::hotkey_modifiers(custom),
                Some(MOD_CONTROL | MOD_SHIFT | MOD_WIN | MOD_NOREPEAT)
            );
            assert_eq!(
                super::super::hotkey_virtual_key(custom.key),
                Some(u32::from(VK_F8))
            );
            assert_eq!(
                super::super::hotkey_virtual_key(HotkeyKey::Backquote),
                Some(u32::from(VK_OEM_3))
            );
            assert_eq!(
                super::super::hotkey_virtual_key(HotkeyKey::Letter('k')),
                Some(u32::from(b'K'))
            );
            assert_eq!(
                super::super::hotkey_virtual_key(HotkeyKey::Digit('5')),
                Some(u32::from(b'5'))
            );
            assert_eq!(super::super::hotkey_virtual_key(HotkeyKey::F(0)), None);
            assert_eq!(super::super::hotkey_virtual_key(HotkeyKey::F(13)), None);
            assert_eq!(
                super::super::hotkey_virtual_key(HotkeyKey::Letter('1')),
                None
            );
            assert_eq!(
                super::super::hotkey_modifiers(HotkeySpec::default_for(SpecPlatform::MacOs)),
                None
            );
            assert_eq!(
                super::super::hotkey_modifiers(HotkeySpec::windows(
                    false,
                    false,
                    false,
                    false,
                    HotkeyKey::Space
                )),
                None
            );
        }

        #[test]
        fn hotkey_spec_parsing_validates_modifiers_and_keys() {
            let parsed = HotkeySpec::parse(SpecPlatform::Windows, "alt + q").unwrap();
            assert_eq!(parsed.canonical(), "Alt+Q");
            assert!(parsed.is_valid());
            assert!(HotkeySpec::parse(SpecPlatform::Windows, "Space").is_err());
            assert!(HotkeySpec::parse(SpecPlatform::Windows, "Ctrl+Alt").is_err());
            assert!(HotkeySpec::parse(SpecPlatform::Windows, "Ctrl+A+B").is_err());
            assert!(HotkeySpec::parse(SpecPlatform::Windows, "Ctrl+F13").is_err());
            assert_eq!(
                HotkeySpec::parse(SpecPlatform::Windows, "Ctrl+`")
                    .unwrap()
                    .canonical(),
                "Ctrl+`"
            );
            assert_eq!(
                HotkeySpec::parse(SpecPlatform::Windows, "Win+Space").unwrap(),
                HotkeySpec::windows(false, false, false, true, HotkeyKey::Space)
            );
            assert!(HotkeySpec::parse(SpecPlatform::Windows, "Command+Space").is_err());
        }

        #[test]
        fn windows_conflict_code_maps_to_typed_conflict() {
            assert_eq!(
                classify_windows_error(1409),
                HotkeyRegistrationError::Conflict
            );
            assert_eq!(
                classify_windows_error(5),
                HotkeyRegistrationError::Backend("Win32 error 5".to_owned())
            );
            assert_eq!(
                HotkeyRegistrationError::Invalid.user_message(HotkeyPlatform::Windows, "Alt+Space"),
                "快捷键 Alt+Space 无效：至少需要一个修饰键，且主键必须在当前系统可用。"
            );
        }

        #[test]
        fn hotkey_constants_convert_to_the_message_expectations() {
            assert_eq!(u32::from(VK_SPACE), 0x20);
            assert!((0..=0xBFFF).contains(&HOTKEY_ID));
            assert_eq!(usize::try_from(HOTKEY_ID), Ok(HOTKEY_ID_AS_WPARAM));
            assert!(is_hotkey_message(WM_HOTKEY, HOTKEY_ID_AS_WPARAM));
            assert!(!is_hotkey_message(WM_HOTKEY, HOTKEY_ID_AS_WPARAM + 1));
            assert!(!is_hotkey_message(WM_QUIT, HOTKEY_ID_AS_WPARAM));
        }

        #[test]
        fn settings_scheme_validation_is_restricted_and_case_insensitive() {
            assert!(is_ms_settings_target("ms-settings:"));
            assert!(is_ms_settings_target("ms-settings:display"));
            assert!(is_ms_settings_target("MS-SETTINGS:privacy"));
            assert!(!is_ms_settings_target(""));
            assert!(!is_ms_settings_target("ms-settings"));
            assert!(!is_ms_settings_target("https://example.com"));
            assert!(!is_ms_settings_target("cmd.exe /c ms-settings:"));
        }

        #[test]
        fn null_window_is_ignored() {
            activate_window(0);
            configure_frameless_window(0);
        }

        #[test]
        fn scope_hotkey_ids_are_disjoint_and_bounded() {
            assert_eq!(scope_hotkey_id(0), Some(0x4D31));
            assert_eq!(scope_hotkey_id(MAX_SCOPE_HOTKEYS - 1), Some(0x4D40));
            assert_eq!(scope_hotkey_id(MAX_SCOPE_HOTKEYS), None);
            for i in 0..MAX_SCOPE_HOTKEYS {
                let id = scope_hotkey_id(i).unwrap();
                assert_ne!(id, HOTKEY_ID);
                assert!((0..=0xBFFF).contains(&id));
            }
        }

        #[test]
        fn lookup_binding_id_matches_only_wm_hotkey() {
            let registered = vec![(0x4D31, "files".to_owned()), (0x4D32, "content".to_owned())];
            assert_eq!(
                lookup_binding_id(WM_HOTKEY, 0x4D31, &registered),
                Some("files")
            );
            assert_eq!(
                lookup_binding_id(WM_HOTKEY, 0x4D32, &registered),
                Some("content")
            );
            assert_eq!(
                lookup_binding_id(WM_HOTKEY, HOTKEY_ID_AS_WPARAM, &registered),
                None
            );
            assert_eq!(lookup_binding_id(WM_QUIT, 0x4D31, &registered), None);
        }

        #[test]
        fn system_theme_query_does_not_panic() {
            let _ = system_uses_light_theme();
        }
    }
}

/// Windows executes PE files without a separate executable permission bit.
pub fn make_executable(_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn atomic_replace_file(
    replacement: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), String> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::{
        Foundation::GetLastError,
        Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            REPLACEFILE_IGNORE_MERGE_ERRORS, REPLACEFILE_WRITE_THROUGH, ReplaceFileW,
        },
    };

    let wide = |path: &std::path::Path| -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let replacement_wide = wide(replacement);
    let target_wide = wide(target);
    if std::fs::symlink_metadata(target).is_ok() {
        // SAFETY: Both paths are live NUL-terminated UTF-16 buffers for the call.
        let replaced = unsafe {
            ReplaceFileW(
                target_wide.as_ptr(),
                replacement_wide.as_ptr(),
                ptr::null(),
                REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_WRITE_THROUGH,
                ptr::null(),
                ptr::null(),
            )
        };
        if replaced != 0 {
            return Ok(());
        }
    }
    // SAFETY: Both paths are live NUL-terminated UTF-16 buffers for the call.
    let moved = unsafe {
        MoveFileExW(
            replacement_wide.as_ptr(),
            target_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved != 0 {
        Ok(())
    } else {
        // SAFETY: Called immediately after the failed Win32 operation.
        Err(format!("atomic replace failed: Win32 error {}", unsafe {
            GetLastError()
        }))
    }
}

#[cfg(not(windows))]
pub fn atomic_replace_file(
    _replacement: &std::path::Path,
    _target: &std::path::Path,
) -> Result<(), String> {
    Err("atomic replace is only available on Windows".to_owned())
}

#[cfg(windows)]
pub use windows::{
    GlobalHotkey, GlobalHotkeySet, activate_window, configure_frameless_window, pick_pipitpkg_file,
    pick_text_file, register, register_bindings, register_spec, shell_open,
    system_uses_light_theme,
};

#[cfg(not(windows))]
mod stub {
    use super::HotkeySpec;
    use pipit_platform_api::hotkey::HotkeyRegistrationError;

    /// Placeholder for the unavailable Windows global hotkey on other targets.
    pub struct GlobalHotkey;

    impl GlobalHotkey {
        pub fn shortcut(&self) -> &str {
            ""
        }

        pub fn spec(&self) -> HotkeySpec {
            HotkeySpec::default_alt_space()
        }
    }

    pub fn register<F>(_callback: F) -> Result<GlobalHotkey, HotkeyRegistrationError>
    where
        F: Fn() + Send + 'static,
    {
        Err(HotkeyRegistrationError::backend(
            "global hotkeys are only available on Windows",
        ))
    }

    pub fn register_spec<F>(
        _spec: HotkeySpec,
        _callback: F,
    ) -> Result<GlobalHotkey, HotkeyRegistrationError>
    where
        F: Fn() + Send + 'static,
    {
        Err(HotkeyRegistrationError::backend(
            "global hotkeys are only available on Windows",
        ))
    }

    /// Placeholder for the unavailable Windows global hotkey set on other targets.
    pub struct GlobalHotkeySet;

    impl GlobalHotkeySet {
        pub fn count(&self) -> usize {
            0
        }
    }

    pub fn register_bindings<F>(
        _bindings: Vec<(String, HotkeySpec)>,
        _callback: F,
    ) -> Result<(GlobalHotkeySet, Vec<(String, String)>), HotkeyRegistrationError>
    where
        F: Fn(&str) + Send + 'static,
    {
        Err(HotkeyRegistrationError::backend(
            "global hotkeys are only available on Windows",
        ))
    }
}

#[cfg(not(windows))]
mod other_platform {
    pub fn activate_window(_hwnd: isize) {}

    pub fn configure_frameless_window(_hwnd: isize) {}

    pub fn shell_open(_target: &str) -> Result<(), String> {
        Err("shell_open is only available on Windows".to_owned())
    }

    pub fn system_uses_light_theme() -> bool {
        false
    }

    pub fn pick_pipitpkg_file() -> Option<std::path::PathBuf> {
        None
    }

    pub fn pick_text_file(_title: &str) -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(not(windows))]
pub use other_platform::*;
#[cfg(not(windows))]
pub use stub::*;

pub use apps::{
    InstalledApp, move_to_recycle_bin, open_in_terminal, open_path, open_path_as_admin, open_url,
    reveal_path, scan_installed_apps, shortcut_target_missing,
};
pub use clipboard::{
    ClipboardCapture, ClipboardText, ClipboardWatcher, start as start_clipboard_watcher,
};
pub use clipboard_store::{
    StoredClipboardEntry, clear as clear_clipboard_store, load as load_clipboard_store,
    persist as persist_clipboard_store,
};
pub use icons::{IconRaster, load_or_extract_icon as load_or_extract_icon_raster};
pub use instance::{
    InstanceAcquisition, PrimaryInstance, acquire as acquire_single_instance,
    signal_existing as signal_existing_instance,
};
pub use windows_shell::{
    ProcessInfo, WindowInfo, center_window_on_monitor, cursor_monitor_bounds, empty_recycle_bin,
    find_window_by_process_names, focus_window, foreground_is_lock_screen, foreground_window,
    list_processes, list_windows, lock_workstation, log_off_user, maximize_window, minimize_window,
    open_recycle_bin, power_off_system, restart_system, restore_window, set_window_topmost,
    sleep_system, snap_window_left, snap_window_right, snap_window_top_left, snap_window_top_right,
    terminate_process,
};

pub fn confirm(title: &str, message: &str) -> bool {
    #[cfg(windows)]
    {
        windows::confirm_message(title, message)
    }

    #[cfg(not(windows))]
    {
        let _ = (title, message);
        false
    }
}

static LAST_EXTERNAL_WINDOW: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);
static ACTIVATION_MONITOR: [std::sync::atomic::AtomicI32; 4] =
    [const { std::sync::atomic::AtomicI32::new(0) }; 4];
static HAS_ACTIVATION_MONITOR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Remembers the window that was foreground immediately before Pipit opened,
/// together with the work area of the monitor that hosted it. Capturing the
/// monitor here (before Pipit is shown/focused) keeps the launcher on the
/// screen the user is actually looking at even when multiple monitors exist.
pub fn remember_foreground_window() {
    use std::sync::atomic::Ordering;
    let hwnd = windows_shell::foreground_window();
    if hwnd != 0 {
        LAST_EXTERNAL_WINDOW.store(hwnd, std::sync::atomic::Ordering::Relaxed);
    }
    let bounds = windows_shell::window_monitor_bounds(hwnd)
        .or_else(windows_shell::cursor_monitor_bounds)
        .filter(|&(left, top, right, bottom)| right > left && bottom > top);
    match bounds {
        Some((left, top, right, bottom)) => {
            ACTIVATION_MONITOR[0].store(left, Ordering::Relaxed);
            ACTIVATION_MONITOR[1].store(top, Ordering::Relaxed);
            ACTIVATION_MONITOR[2].store(right, Ordering::Relaxed);
            ACTIVATION_MONITOR[3].store(bottom, Ordering::Relaxed);
            HAS_ACTIVATION_MONITOR.store(true, Ordering::Release);
        }
        None => HAS_ACTIVATION_MONITOR.store(false, Ordering::Release),
    }
}

/// Returns the last remembered external window handle, or zero when none exists.
pub fn last_foreground_window() -> isize {
    LAST_EXTERNAL_WINDOW.load(std::sync::atomic::Ordering::Relaxed)
}

/// Work area `(left, top, right, bottom)` of the monitor remembered when the
/// launcher was shown, if any.
pub fn activation_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
    use std::sync::atomic::Ordering;
    if !HAS_ACTIVATION_MONITOR.load(Ordering::Acquire) {
        return None;
    }
    Some((
        ACTIVATION_MONITOR[0].load(Ordering::Relaxed),
        ACTIVATION_MONITOR[1].load(Ordering::Relaxed),
        ACTIVATION_MONITOR[2].load(Ordering::Relaxed),
        ACTIVATION_MONITOR[3].load(Ordering::Relaxed),
    ))
}

/// Returns whether `hwnd` is a valid window that currently owns the foreground.
pub fn is_foreground_window(hwnd: isize) -> bool {
    windows_shell::is_foreground_window(hwnd)
}

/// Returns whether `hwnd` still refers to an existing top-level window.
pub fn window_exists(hwnd: isize) -> bool {
    windows_shell::window_exists(hwnd)
}

/// Best-effort move of `hwnd` onto the virtual desktop that is currently active
/// so activating it does not switch the user away from the desktop they are on.
/// Uses `IVirtualDesktopManager::MoveWindowToDesktop` with the desktop id of
/// the current foreground window; every failure is ignored.
#[cfg(windows)]
pub fn move_window_to_current_virtual_desktop(hwnd: isize) {
    virtual_desktop::move_to_current_desktop(hwnd);
}

#[cfg(not(windows))]
pub fn move_window_to_current_virtual_desktop(_hwnd: isize) {}

#[cfg(windows)]
mod virtual_desktop {
    use std::{ffi::c_void, ptr::null_mut};

    use windows_sys::Win32::Foundation::HWND;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_VIRTUAL_DESKTOP_MANAGER: Guid = Guid {
        data1: 0xAA50_9086,
        data2: 0x5CA9,
        data3: 0x4C25,
        data4: [0x8F, 0x95, 0x58, 0x9D, 0x3C, 0x07, 0xB4, 0x8A],
    };
    const IID_VIRTUAL_DESKTOP_MANAGER: Guid = Guid {
        data1: 0xA5CD_92FF,
        data2: 0x29BE,
        data3: 0x454C,
        data4: [0x8D, 0x04, 0xD8, 0x28, 0x79, 0xFB, 0x3F, 0x1B],
    };

    type HResult = i32;

    #[repr(C)]
    struct VirtualDesktopManagerVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        is_window_on_current_virtual_desktop:
            unsafe extern "system" fn(*mut c_void, HWND, *mut i32) -> HResult,
        get_window_desktop_id: unsafe extern "system" fn(*mut c_void, HWND, *mut Guid) -> HResult,
        move_window_to_desktop:
            unsafe extern "system" fn(*mut c_void, HWND, *const Guid) -> HResult,
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> HResult;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            outer: *mut c_void,
            cls_context: u32,
            riid: *const Guid,
            instance: *mut *mut c_void,
        ) -> HResult;
    }

    pub fn move_to_current_desktop(hwnd: isize) {
        let fg = super::windows_shell::foreground_window();
        if hwnd == 0 || fg == 0 || fg == hwnd {
            return;
        }
        // SAFETY: COM is initialized on this thread before any interface call,
        // every pointer is a live stack value, and the COM object's vtable is
        // only invoked while the object is alive. All failures are ignored.
        unsafe {
            let init = CoInitializeEx(null_mut(), 0x2 | 0x4);
            let initialized = init >= 0;
            let mut manager: *mut c_void = null_mut();
            if CoCreateInstance(
                &CLSID_VIRTUAL_DESKTOP_MANAGER,
                null_mut(),
                0x17,
                &IID_VIRTUAL_DESKTOP_MANAGER,
                &mut manager,
            ) >= 0
                && !manager.is_null()
            {
                let vtable = *(manager as *const *const VirtualDesktopManagerVtbl);
                let window = hwnd as HWND;
                let mut on_current = 0i32;
                if ((*vtable).is_window_on_current_virtual_desktop)(
                    manager,
                    window,
                    &mut on_current,
                ) >= 0
                    && on_current == 0
                {
                    let mut desktop = Guid {
                        data1: 0,
                        data2: 0,
                        data3: 0,
                        data4: [0; 8],
                    };
                    if ((*vtable).get_window_desktop_id)(manager, fg as HWND, &mut desktop) >= 0 {
                        let _ = ((*vtable).move_window_to_desktop)(manager, window, &desktop);
                    }
                }
                ((*vtable).release)(manager);
            }
            if initialized {
                CoUninitialize();
            }
        }
    }
}

/// Resolves an allowlisted executable name through the per-user or machine
/// Windows `App Paths` registry keys.
///
/// This keeps plugin process launches to executable names instead of accepting
/// arbitrary filesystem paths while still finding installed desktop apps that
/// are not on `PATH`.
pub fn resolve_app_path(program: &str) -> Option<std::path::PathBuf> {
    let program = program.trim();
    if program.is_empty()
        || program.len() > 128
        || program.contains(['/', '\\', '*', '?', ':', '"', '\0'])
        || program.contains("..")
    {
        return None;
    }
    #[cfg(windows)]
    let executable = if program.to_ascii_lowercase().ends_with(".exe") {
        program.to_owned()
    } else {
        format!("{program}.exe")
    };

    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
        };

        let subkey =
            format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{executable}")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let mut buffer = vec![0u16; 32 * 1024];
            let mut bytes = u32::try_from(buffer.len() * std::mem::size_of::<u16>()).ok()?;
            // SAFETY: The subkey is NUL-terminated, the optional value name is
            // null to read the key's default value, and `buffer` is writable
            // for exactly `bytes` bytes. RRF_RT_REG_SZ restricts the result to
            // a NUL-terminated UTF-16 string.
            let status = unsafe {
                RegGetValueW(
                    root,
                    subkey.as_ptr(),
                    null(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buffer.as_mut_ptr().cast(),
                    &raw mut bytes,
                )
            };
            if status != 0 || bytes < 2 {
                continue;
            }
            let units = usize::try_from(bytes).ok()?.div_euclid(2);
            let end = buffer[..units.min(buffer.len())]
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(units.min(buffer.len()));
            let raw = String::from_utf16_lossy(&buffer[..end]);
            let path = std::path::PathBuf::from(raw.trim());
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

const MAX_SETTINGS_URI_BYTES: usize = 512;

/// Opens an operating-system settings page.
///
/// Windows accepts `ms-settings:` URIs through `ShellExecuteW`.
pub fn open_settings_uri(uri: &str) -> Result<(), String> {
    if uri.is_empty() || uri.len() > MAX_SETTINGS_URI_BYTES {
        return Err("settings URI is empty or too long".to_owned());
    }
    if uri
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("settings URI contains a control character or whitespace".to_owned());
    }

    #[cfg(windows)]
    {
        shell_open(uri)
    }

    #[cfg(not(windows))]
    {
        let _ = uri;
        Err("opening system settings is only available on Windows".to_owned())
    }
}

#[cfg(test)]
mod settings_uri_tests {
    use super::{open_settings_uri, resolve_app_path};

    #[test]
    fn app_path_resolution_rejects_paths_and_traversal() {
        assert!(resolve_app_path("").is_none());
        assert!(resolve_app_path(r"C:\Windows\System32\cmd.exe").is_none());
        assert!(resolve_app_path(r"..\cmd").is_none());
    }

    #[test]
    fn rejects_malformed_settings_uris() {
        assert!(open_settings_uri("").is_err());
        assert!(open_settings_uri("ms-settings:display\n").is_err());
        assert!(open_settings_uri("https://example.com").is_err());
        assert!(open_settings_uri(&format!("ms-settings:{}", "a".repeat(600))).is_err());
    }
}
