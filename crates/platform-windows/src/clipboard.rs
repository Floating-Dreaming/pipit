//! Opt-in clipboard text monitoring via Win32 messages.
//!
//! This module never writes to the clipboard and never logs or persists its
//! contents. Applications must opt in before starting a watcher.

use pipit_protocol::view::{ClipboardImageInfo, ClipboardSkipReason};

/// One committed clipboard text update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardText {
    pub sequence: u64,
    pub text: String,
}

/// One committed clipboard capture handed to the application.
///
/// Images are staged under the bounded session image directory; `Skipped`
/// reports a rejected image without carrying pixels or paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardCapture {
    Text(ClipboardText),
    Image(ClipboardImageInfo),
    Skipped(ClipboardSkipReason),
}

#[cfg(windows)]
const CF_UNICODETEXT_FORMAT: u32 = 13;
#[cfg(windows)]
const CF_DIB_FORMAT: u32 = 8;
#[cfg(windows)]
const CF_DIBV5_FORMAT: u32 = 17;
#[cfg(any(windows, test))]
const MAX_CLIPBOARD_BYTES: usize = 64 * 1024;
#[cfg(any(windows, test))]
const MAX_TEXT_BYTES: usize = 64 * 1024;

#[cfg(any(windows, test))]
fn sensitive_formats_block(
    exclude_present: bool,
    history_format_present: bool,
    history_allows: bool,
) -> bool {
    exclude_present || (history_format_present && !history_allows)
}

#[cfg(any(windows, test))]
fn history_dword_allows(bytes: &[u8]) -> bool {
    if bytes.len() < size_of::<u32>() {
        return false;
    }

    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) != 0
}

#[cfg(any(windows, test))]
fn decode_clipboard_text_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < size_of::<u16>()
        || !bytes.len().is_multiple_of(size_of::<u16>())
        || bytes.len() > MAX_CLIPBOARD_BYTES
    {
        return None;
    }

    let (chunks, _) = bytes.as_chunks::<2>();
    let mut units = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let unit = u16::from_le_bytes(*chunk);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }

    let mut decoded = String::with_capacity(units.len().min(MAX_TEXT_BYTES));
    for character in char::decode_utf16(units) {
        let character = character.ok()?;
        if decoded.len().checked_add(character.len_utf8())? > MAX_TEXT_BYTES {
            return None;
        }
        decoded.push(character);
    }
    Some(decoded)
}

#[cfg(windows)]
mod windows {
    use std::{
        cell::{Cell, RefCell},
        panic::{AssertUnwindSafe, catch_unwind},
        ptr::{null, null_mut},
        slice,
        sync::{
            OnceLock,
            mpsc::{self, SyncSender},
        },
        thread::{self, JoinHandle, ThreadId},
        time::Duration,
    };

    use windows_sys::Win32::{
        Foundation::{GetLastError, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            DataExchange::{
                AddClipboardFormatListener, CloseClipboard, GetClipboardData,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                RemoveClipboardFormatListener,
            },
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            HWND_MESSAGE, IsWindow, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
            TranslateMessage, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DESTROY, WNDCLASSEXW,
        },
    };

    use super::{
        CF_DIBV5_FORMAT, CF_DIB_FORMAT, CF_UNICODETEXT_FORMAT, ClipboardCapture,
        ClipboardSkipReason, ClipboardText, decode_clipboard_text_bytes, history_dword_allows,
        sensitive_formats_block,
    };
    use crate::clipboard_image::{self, ClipboardImageKind};

    const OPEN_RETRY_ATTEMPTS: usize = 5;
    const OPEN_RETRY_DELAY: Duration = Duration::from_millis(10);
    const EXCLUDE_FORMAT_NAME: &str = "ExcludeClipboardContentFromMonitorProcessing";
    const HISTORY_FORMAT_NAME: &str = "CanIncludeInClipboardHistory";
    const PNG_FORMAT_NAME: &str = "PNG";
    /// Raw PNG bytes are copied from the clipboard under this bound before the
    /// stricter 8 MiB staged-file limit is applied after the clipboard closes.
    const MAX_PNG_SOURCE_BYTES: usize = 16 * 1024 * 1024;

    type ClipboardCallback = Box<dyn Fn(ClipboardCapture)>;

    thread_local! {
        static CALLBACK: RefCell<Option<ClipboardCallback>> = const { RefCell::new(None) };
        static NEXT_SEQUENCE: Cell<u64> = const { Cell::new(1) };
    }

    static SENSITIVE_FORMATS: OnceLock<Result<SensitiveFormats, String>> = OnceLock::new();

    #[derive(Clone, Copy)]
    struct SensitiveFormats {
        exclude: u32,
        history: u32,
        png: u32,
    }

    /// Owns the clipboard listener thread and its message-only window.
    ///
    /// The callback runs on the watcher thread. It should hand the value to an
    /// application channel and return promptly.
    pub struct ClipboardWatcher {
        worker: Option<JoinHandle<()>>,
        thread_id: ThreadId,
        hwnd: isize,
    }

    impl Drop for ClipboardWatcher {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                // SAFETY: The non-zero value is the live message-only window
                // created by this watcher. PostMessageW passes only scalar
                // values; it does not dereference application memory.
                unsafe {
                    let _ = PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }

            // A callback can indirectly release an externally shared watcher.
            // Avoid joining from the worker itself; dropping JoinHandle detaches
            // it so the queued WM_CLOSE still ends the loop.
            if thread::current().id() == self.thread_id {
                return;
            }

            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    #[derive(Clone, Copy)]
    struct ReadyWindow {
        thread_id: ThreadId,
        hwnd: isize,
    }

    /// Starts an opt-in clipboard text watcher.
    ///
    /// Registration completes before this function returns. A failure to create
    /// the message-only window or attach the listener is reported as `Err`.
    pub fn start<F>(callback: F) -> Result<ClipboardWatcher, String>
    where
        F: Fn(ClipboardCapture) + Send + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("pipit-clipboard-watcher".to_owned())
            .spawn(move || watcher_thread(callback, sender))
            .map_err(|error| format!("failed to start clipboard watcher thread: {error}"))?;

        match receiver.recv() {
            Ok(Ok(ready)) => Ok(ClipboardWatcher {
                worker: Some(worker),
                thread_id: ready.thread_id,
                hwnd: ready.hwnd,
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = worker.join();
                Err(format!(
                    "clipboard watcher stopped before reporting readiness: {error}"
                ))
            }
        }
    }

    fn watcher_thread<F>(callback: F, sender: SyncSender<Result<ReadyWindow, String>>)
    where
        F: Fn(ClipboardCapture) + 'static,
    {
        CALLBACK.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(callback));
        });
        NEXT_SEQUENCE.set(1);
        let _callback_reset = CallbackReset;

        let window = match WatcherWindow::create() {
            Ok(window) => window,
            Err(error) => {
                let _ = sender.send(Err(error));
                return;
            }
        };

        let ready = ReadyWindow {
            thread_id: thread::current().id(),
            hwnd: window.hwnd as isize,
        };
        if sender.send(Ok(ready)).is_err() {
            return;
        }

        run_message_loop();
    }

    struct CallbackReset;

    impl Drop for CallbackReset {
        fn drop(&mut self) {
            CALLBACK.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }

    struct WatcherWindow {
        hwnd: HWND,
    }

    impl WatcherWindow {
        fn create() -> Result<Self, String> {
            let _formats = sensitive_formats()?;
            let class_name = wide_null("Pipit.ClipboardWatcher.M0");
            let window_name = wide_null("Pipit clipboard watcher");

            // SAFETY: A null module name requests the handle of the executable
            // containing the calling code; no pointer is dereferenced by Rust.
            let instance = unsafe { GetModuleHandleW(null()) };
            if instance.is_null() {
                return Err(window_error("GetModuleHandleW"));
            }

            let window_class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>())
                    .map_err(|_| "WNDCLASSEXW size overflows u32".to_owned())?,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class_name.as_ptr(),
                ..WNDCLASSEXW::default()
            };

            // SAFETY: `window_class` is fully initialized, its class-name
            // pointer remains live for the call, and the callback is a valid
            // extern "system" function using the Win32 WndProc ABI.
            let atom = unsafe { RegisterClassExW(&window_class) };
            if atom == 0 {
                let error = last_windows_error();
                if error != windows_sys::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS {
                    return Err(format!(
                        "RegisterClassExW failed for clipboard watcher (Win32 error {error})"
                    ));
                }
            }

            // SAFETY: Both class and window names are live NUL-terminated UTF-16
            // buffers. HWND_MESSAGE creates a message-only window owned by the
            // calling thread, and all optional handles/pointers are null.
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    window_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    instance,
                    null(),
                )
            };
            if hwnd.is_null() {
                return Err(window_error("CreateWindowExW"));
            }

            let window = Self { hwnd };
            // SAFETY: `window.hwnd` is a live top-level message-only window on
            // this thread, which is the handle contract for the listener API.
            if unsafe { AddClipboardFormatListener(window.hwnd) } == 0 {
                return Err(window_error("AddClipboardFormatListener"));
            }
            Ok(window)
        }
    }

    impl Drop for WatcherWindow {
        fn drop(&mut self) {
            // SAFETY: The handle is owned by this thread and was returned by
            // CreateWindowExW. IsWindow validates it before cleanup; the USER
            // calls accept the handle by value and report failure without
            // exposing memory to Rust.
            unsafe {
                if IsWindow(self.hwnd) != 0 {
                    let _ = RemoveClipboardFormatListener(self.hwnd);
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_CLIPBOARDUPDATE => {
                handle_clipboard_update(hwnd);
                0
            }
            WM_DESTROY => {
                // SAFETY: The window is valid while WM_DESTROY is being
                // dispatched. Removing the listener is idempotent, and
                // PostQuitMessage only queues WM_QUIT for this thread.
                unsafe {
                    let _ = RemoveClipboardFormatListener(hwnd);
                    PostQuitMessage(0);
                }
                0
            }
            _ => {
                // SAFETY: DefWindowProcW is the required default handler for
                // messages not consumed by this valid window procedure.
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
    }

    fn run_message_loop() {
        let mut message = MSG::default();
        loop {
            // SAFETY: `message` is a live, properly aligned MSG buffer. A null
            // HWND retrieves messages for this thread; GetMessageW blocks until
            // a message, WM_QUIT, or an error.
            let result = unsafe { GetMessageW(&raw mut message, null_mut(), 0, 0) };
            if result <= 0 {
                break;
            }

            // SAFETY: GetMessageW just populated `message`. TranslateMessage and
            // DispatchMessageW accept its address and route it to our WndProc.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }

    enum ClipboardRead {
        Text(String),
        Image {
            kind: ClipboardImageKind,
            bytes: Vec<u8>,
        },
        Skipped(ClipboardSkipReason),
    }

    fn handle_clipboard_update(hwnd: HWND) {
        let Ok(formats) = sensitive_formats() else {
            return;
        };
        let Some(read) = read_clipboard_payload(hwnd, formats) else {
            return;
        };
        let sequence = NEXT_SEQUENCE.get();
        let Some(next_sequence) = sequence.checked_add(1) else {
            quit_after_callback_failure(1);
            return;
        };
        NEXT_SEQUENCE.set(next_sequence);
        // The clipboard is already closed here: decode, encode and stage on
        // this watcher thread, never while holding the clipboard open.
        let capture = match read {
            ClipboardRead::Text(text) => ClipboardCapture::Text(ClipboardText { sequence, text }),
            ClipboardRead::Image { kind, bytes } => {
                match clipboard_image::stage_captured_image(sequence, kind, &bytes) {
                    Ok(info) => ClipboardCapture::Image(info),
                    Err(reason) => ClipboardCapture::Skipped(reason),
                }
            }
            ClipboardRead::Skipped(reason) => ClipboardCapture::Skipped(reason),
        };
        emit_clipboard_capture(capture);
    }

    fn read_clipboard_payload(owner: HWND, formats: SensitiveFormats) -> Option<ClipboardRead> {
        for attempt in 0..OPEN_RETRY_ATTEMPTS {
            if open_clipboard(owner) {
                let _open_guard = ClipboardOpenGuard;
                return read_with_clipboard_open(formats);
            }

            if attempt + 1 < OPEN_RETRY_ATTEMPTS {
                // This runs only on the watcher thread, never the UI thread.
                thread::sleep(OPEN_RETRY_DELAY);
            }
        }
        None
    }

    fn read_with_clipboard_open(formats: SensitiveFormats) -> Option<ClipboardRead> {
        let exclude_present = clipboard_format_available(formats.exclude);
        let history_present = clipboard_format_available(formats.history);
        let history_allows = if history_present {
            history_dword_allows_history(formats.history)
        } else {
            false
        };
        if sensitive_formats_block(exclude_present, history_present, history_allows) {
            return None;
        }

        // Text wins when the clipboard offers both text and an image
        // (browsers, spreadsheet cells).
        if clipboard_format_available(CF_UNICODETEXT_FORMAT) {
            let text_handle = clipboard_data(CF_UNICODETEXT_FORMAT)?;
            let text = with_locked_global(text_handle, decode_clipboard_text_bytes).flatten()?;
            return Some(ClipboardRead::Text(text));
        }

        // First available image format wins: registered PNG, CF_DIBV5, CF_DIB.
        let mut skipped = None;
        for (format, kind, max_bytes) in [
            (
                formats.png,
                ClipboardImageKind::Png,
                MAX_PNG_SOURCE_BYTES,
            ),
            (
                CF_DIBV5_FORMAT,
                ClipboardImageKind::Dib,
                clipboard_image::MAX_IMAGE_DECODE_BYTES.saturating_add(4096),
            ),
            (
                CF_DIB_FORMAT,
                ClipboardImageKind::Dib,
                clipboard_image::MAX_IMAGE_DECODE_BYTES.saturating_add(4096),
            ),
        ] {
            if !clipboard_format_available(format) {
                continue;
            }
            let Some(handle) = clipboard_data(format) else {
                continue;
            };
            let Some(outcome) = with_locked_global(handle, |bytes| {
                if bytes.len() > max_bytes {
                    ClipboardRead::Skipped(ClipboardSkipReason::TooLarge)
                } else {
                    ClipboardRead::Image {
                        kind,
                        bytes: bytes.to_vec(),
                    }
                }
            }) else {
                continue;
            };
            match outcome {
                ClipboardRead::Image { .. } => return Some(outcome),
                ClipboardRead::Skipped(reason) => skipped = Some(reason),
                ClipboardRead::Text(_) => {}
            }
        }
        skipped.map(ClipboardRead::Skipped)
    }

    fn history_dword_allows_history(format: u32) -> bool {
        let Some(handle) = clipboard_data(format) else {
            return false;
        };
        with_locked_global(handle, history_dword_allows).unwrap_or(false)
    }

    fn open_clipboard(owner: HWND) -> bool {
        // SAFETY: `owner` is this watcher thread's live message-only window.
        // OpenClipboard takes the handle by value and associates ownership with
        // the calling thread until the matching guard calls CloseClipboard.
        unsafe { OpenClipboard(owner) != 0 }
    }

    struct ClipboardOpenGuard;

    impl Drop for ClipboardOpenGuard {
        fn drop(&mut self) {
            // SAFETY: This guard is created on the same thread immediately after
            // OpenClipboard succeeds, so CloseClipboard releases this thread's
            // open clipboard exactly once.
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    fn clipboard_format_available(format: u32) -> bool {
        // SAFETY: The standard or registered clipboard format ID is a scalar.
        // IsClipboardFormatAvailable does not dereference Rust memory.
        unsafe { IsClipboardFormatAvailable(format) != 0 }
    }

    fn clipboard_data(format: u32) -> Option<HGLOBAL> {
        // SAFETY: The clipboard is open on this thread, and `format` is a
        // standard or successfully registered clipboard format. The returned
        // handle remains owned by the clipboard and is not freed here.
        let handle = unsafe { GetClipboardData(format) };
        (!handle.is_null()).then_some(handle)
    }

    fn with_locked_global<T>(handle: HGLOBAL, read: impl FnOnce(&[u8]) -> T) -> Option<T> {
        // SAFETY: `handle` is a non-null clipboard HGLOBAL and the clipboard is
        // open on this thread. GlobalSize reports the current allocation size.
        let size = unsafe { GlobalSize(handle) };
        if size == 0 {
            return None;
        }

        // SAFETY: GlobalSize succeeded, so the handle refers to a global memory
        // object. GlobalLock returns null on failure and otherwise a pointer
        // valid until the matching GlobalUnlock in the guard below.
        let pointer = unsafe { GlobalLock(handle) };
        if pointer.is_null() {
            return None;
        }
        let _lock_guard = GlobalLockGuard { handle };

        // SAFETY: GlobalLock returned a non-null pointer to an allocation of at
        // least `size` readable bytes. The slice does not escape this closure,
        // the clipboard remains open, and the guard unlocks even on early return.
        let bytes = unsafe { slice::from_raw_parts(pointer.cast::<u8>(), size) };
        Some(read(bytes))
    }

    struct GlobalLockGuard {
        handle: HGLOBAL,
    }

    impl Drop for GlobalLockGuard {
        fn drop(&mut self) {
            // SAFETY: This guard exists only after a successful GlobalLock on
            // the same thread, and each lock is paired with one unlock.
            unsafe {
                let _ = GlobalUnlock(self.handle);
            }
        }
    }

    fn emit_clipboard_capture(capture: ClipboardCapture) {
        let outcome = CALLBACK.with(|slot| {
            let Ok(slot) = slot.try_borrow() else {
                return Ok(());
            };
            let Some(callback) = slot.as_deref() else {
                return Ok(());
            };

            catch_unwind(AssertUnwindSafe(|| {
                callback(capture);
            }))
        });

        if outcome.is_err() {
            quit_after_callback_failure(1);
        }
    }

    fn quit_after_callback_failure(exit_code: i32) {
        // SAFETY: PostQuitMessage has no pointer arguments and queues WM_QUIT
        // for the watcher thread's message loop.
        unsafe {
            PostQuitMessage(exit_code);
        }
    }

    fn sensitive_formats() -> Result<SensitiveFormats, String> {
        match SENSITIVE_FORMATS.get_or_init(register_sensitive_formats) {
            Ok(formats) => Ok(*formats),
            Err(error) => Err(error.clone()),
        }
    }

    fn register_sensitive_formats() -> Result<SensitiveFormats, String> {
        let exclude_name = wide_null(EXCLUDE_FORMAT_NAME);
        let history_name = wide_null(HISTORY_FORMAT_NAME);

        // SAFETY: Both names are live NUL-terminated UTF-16 buffers. Registration
        // only returns a process-wide clipboard format identifier.
        let exclude = unsafe { RegisterClipboardFormatW(exclude_name.as_ptr()) };
        if exclude == 0 {
            return Err(window_error(
                "register ExcludeClipboardContentFromMonitorProcessing",
            ));
        }
        // SAFETY: Same buffer and format-registration contract as above.
        let history = unsafe { RegisterClipboardFormatW(history_name.as_ptr()) };
        if history == 0 {
            return Err(window_error("register CanIncludeInClipboardHistory"));
        }
        let png_name = wide_null(PNG_FORMAT_NAME);
        // SAFETY: Same buffer and format-registration contract as above.
        let png = unsafe { RegisterClipboardFormatW(png_name.as_ptr()) };
        if png == 0 {
            return Err(window_error("register PNG"));
        }

        Ok(SensitiveFormats {
            exclude,
            history,
            png,
        })
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_windows_error() -> u32 {
        // SAFETY: GetLastError has no preconditions and reads thread-local state.
        // Callers invoke it immediately after the failed Win32 API call.
        unsafe { GetLastError() }
    }

    fn window_error(operation: &str) -> String {
        format!("{operation} failed (Win32 error {})", last_windows_error())
    }
}

#[cfg(windows)]
pub use windows::{ClipboardWatcher, start};

#[cfg(not(windows))]
mod stub {
    use super::ClipboardCapture;

    /// Placeholder for the unavailable Windows clipboard watcher.
    pub struct ClipboardWatcher;

    pub fn start<F>(_callback: F) -> Result<ClipboardWatcher, String>
    where
        F: Fn(ClipboardCapture) + Send + 'static,
    {
        Err("clipboard monitoring is only available on Windows".to_owned())
    }
}

#[cfg(not(windows))]
pub use stub::{ClipboardWatcher, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclude_format_blocks_and_history_dword_zero_blocks() {
        assert!(sensitive_formats_block(true, false, false));
        assert!(sensitive_formats_block(true, true, true));
        assert!(sensitive_formats_block(false, true, false));
        assert!(!sensitive_formats_block(false, false, false));
        assert!(!sensitive_formats_block(false, true, true));
    }

    #[test]
    fn history_dword_requires_four_bytes_and_a_nonzero_value() {
        assert!(!history_dword_allows(&[]));
        assert!(!history_dword_allows(&[1, 0, 0]));
        assert!(!history_dword_allows(&[0, 0, 0, 0]));
        assert!(history_dword_allows(&[1, 0, 0, 0]));
        assert!(history_dword_allows(&[0, 0, 0, 1]));
        assert!(history_dword_allows(&[1, 0, 0, 0, 99]));
    }

    #[test]
    fn clipboard_utf16_decodes_until_the_first_nul() {
        let mut bytes = Vec::new();
        for unit in "Pipit 剪贴板 🪶".encode_utf16().chain([0, b'x' as u16]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }

        assert_eq!(
            decode_clipboard_text_bytes(&bytes).as_deref(),
            Some("Pipit 剪贴板 🪶")
        );
    }

    #[test]
    fn clipboard_utf16_rejects_malformed_and_unpaired_surrogates() {
        assert_eq!(decode_clipboard_text_bytes(&[]), None);
        assert_eq!(decode_clipboard_text_bytes(&[0]), None);
        assert_eq!(decode_clipboard_text_bytes(&[0, 0, 0]), None);
        assert_eq!(decode_clipboard_text_bytes(&[0x00, 0xD8]), None);
        assert_eq!(decode_clipboard_text_bytes(&[0, 0]), Some(String::new()));
    }

    #[test]
    fn clipboard_size_is_limited_to_64_kib_before_decoding() {
        let exact = vec![0_u8; MAX_CLIPBOARD_BYTES];
        assert_eq!(decode_clipboard_text_bytes(&exact), Some(String::new()));

        let too_large = vec![0_u8; MAX_CLIPBOARD_BYTES + 2];
        assert_eq!(decode_clipboard_text_bytes(&too_large), None);
    }

    #[test]
    fn decoded_utf8_is_also_limited_to_64_kib() {
        let mut bytes = Vec::new();
        for unit in "字".repeat(21_845).encode_utf16().chain("a".encode_utf16()) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_clipboard_text_bytes(&bytes).expect("exactly 64 KiB of UTF-8");
        assert_eq!(decoded.len(), MAX_TEXT_BYTES);

        bytes.extend_from_slice(&('字' as u16).to_le_bytes());
        assert_eq!(decode_clipboard_text_bytes(&bytes), None);
    }
}
