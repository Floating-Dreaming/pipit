//! C ABI boundary for the statically linked AppKit and Accessibility adapters.
use crate::{
    clipboard::{ClipboardCapture, ClipboardText},
    clipboard_image::{self, ImageKindAction},
    icons::IconRaster,
    windows_shell::WindowInfo,
};
use pipit_protocol::view::ClipboardSkipReason;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
};

type TextSink = extern "C" fn(*mut c_void, isize, *const c_char);
type ImageSink = extern "C" fn(*mut c_void, isize, i32, *const u8, usize);
type WindowSink = extern "C" fn(*mut c_void, isize, i32, *const c_char, *const c_char);
unsafe extern "C" {
    fn pipit_icon(path: *const c_char, pixels: *mut u8, side: usize) -> bool;
    fn pipit_watch(context: *mut c_void, sink: TextSink, image_sink: ImageSink) -> *mut c_void;
    fn pipit_unwatch(handle: *mut c_void);
    fn pipit_protect(input: *const u8, len: usize, out: *mut u8, cap: usize, seal: bool) -> isize;
    fn pipit_windows(context: *mut c_void, limit: usize, sink: WindowSink);
    fn pipit_window_action(id: isize, operation: i32) -> i32;
    fn pipit_ax_trusted() -> bool;
    fn pipit_front() -> isize;
    fn pipit_confirm(title: *const c_char, message: *const c_char) -> bool;
    fn pipit_pick(title: *const c_char, package: bool, output: *mut c_char, len: usize) -> bool;
    fn pipit_light() -> bool;
}

pub fn extract_icon_raster(path: &Path) -> Result<IconRaster, String> {
    const SIDE: usize = 48;
    if !path.is_absolute() {
        return Err("图标路径必须是绝对路径".into());
    }
    let path = CString::new(path.to_str().ok_or("非 UTF-8 路径")?).map_err(|e| e.to_string())?;
    let mut rgba = vec![0; SIDE * SIDE * 4];
    // SAFETY: AppKit writes exactly one RGBA bitmap into this allocation synchronously.
    if !unsafe { pipit_icon(path.as_ptr(), rgba.as_mut_ptr(), SIDE) } {
        return Err("未找到系统图标".into());
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for value in &mut pixel[..3] {
                *value = ((u32::from(*value) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Ok(IconRaster {
        width: SIDE as u32,
        height: SIDE as u32,
        rgba,
    })
}

type CallbackFn = Box<dyn Fn(ClipboardCapture) + Send>;
type Callback = Arc<std::sync::Mutex<CallbackFn>>;

/// One clipboard image handed over by Swift's background image queue. The raw
/// bytes were already copied out of the pasteboard callback's lifetime.
enum ImageJob {
    Png { sequence: u64, bytes: Vec<u8> },
    Skipped(ClipboardSkipReason),
}

struct WatchContext {
    callback: Callback,
    images: SyncSender<ImageJob>,
}

fn invoke_callback(callback: &Callback, capture: ClipboardCapture) {
    // A panic must never unwind across a Swift callback boundary or kill the
    // image worker.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Ok(callback) = callback.lock() {
            callback(capture);
        }
    }));
}

pub struct ClipboardWatcher {
    handle: *mut c_void,
    context: Option<Box<WatchContext>>,
    worker: Option<JoinHandle<()>>,
}
impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        // SAFETY: The non-Send guard invalidates the main run-loop timer and
        // drains Swift's image queue before the callback allocation is
        // released. Swift owns the opaque handle.
        unsafe {
            pipit_unwatch(self.handle);
        }
        // Closing the image channel lets the worker finish the in-flight job
        // and exit before the callback allocation is released.
        self.context = None;
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}
extern "C" fn changed(context: *mut c_void, sequence: isize, text: *const c_char) {
    // SAFETY: Swift invokes synchronously on the main thread with a live
    // context and a temporary NUL-terminated UTF-8 string.
    let (context, text) = unsafe { (&*context.cast::<WatchContext>(), CStr::from_ptr(text)) };
    if let Ok(text) = text.to_str() {
        invoke_callback(
            &context.callback,
            ClipboardCapture::Text(ClipboardText {
                sequence: sequence as u64,
                text: text.to_owned(),
            }),
        );
    }
}
extern "C" fn changed_image(
    context: *mut c_void,
    version: isize,
    kind: i32,
    bytes: *const u8,
    len: usize,
) {
    // SAFETY: Swift invokes this from its background image queue (any thread)
    // with a live context and either a null pointer with a zero length or a
    // buffer of `len` readable bytes valid for the duration of this call. The
    // bounded copy below finishes before returning; the pointer never escapes.
    let context = unsafe { &*context.cast::<WatchContext>() };
    // A panic must never unwind across the Swift dispatch queue callback.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let job = build_image_job(version, kind, bytes, len);
        let _ = context.images.try_send(job);
    }));
}
fn build_image_job(version: isize, kind: i32, bytes: *const u8, len: usize) -> ImageJob {
    match clipboard_image::image_kind_action(kind) {
        ImageKindAction::StagePng => {
            if len > clipboard_image::MAX_SWIFT_IMAGE_BYTES {
                return ImageJob::Skipped(ClipboardSkipReason::TooLarge);
            }
            if len == 0 || bytes.is_null() {
                return ImageJob::Skipped(ClipboardSkipReason::Unsupported);
            }
            // SAFETY: `bytes` is non-null and points to `len` readable bytes
            // for this call; `len` is bounded by MAX_SWIFT_IMAGE_BYTES above.
            let copy = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
            ImageJob::Png {
                sequence: version as u64,
                bytes: copy,
            }
        }
        ImageKindAction::SkipTooLarge => ImageJob::Skipped(ClipboardSkipReason::TooLarge),
        ImageKindAction::SkipUnsupported => ImageJob::Skipped(ClipboardSkipReason::Unsupported),
    }
}
fn image_worker(receiver: Receiver<ImageJob>, callback: Callback) {
    while let Ok(job) = receiver.recv() {
        // One failed job must never stop the worker from draining the channel.
        let capture = match job {
            ImageJob::Png { sequence, bytes } => {
                match clipboard_image::stage_captured_image(sequence, &bytes) {
                    Ok(info) => ClipboardCapture::Image(info),
                    Err(reason) => ClipboardCapture::Skipped(reason),
                }
            }
            ImageJob::Skipped(reason) => ClipboardCapture::Skipped(reason),
        };
        invoke_callback(&callback, capture);
    }
}
pub fn start<F>(callback: F) -> Result<ClipboardWatcher, String>
where
    F: Fn(ClipboardCapture) + Send + 'static,
{
    let callback_fn: CallbackFn = Box::new(callback);
    let callback: Callback = Arc::new(std::sync::Mutex::new(callback_fn));
    let (sender, receiver) = mpsc::sync_channel::<ImageJob>(1);
    let worker_callback = Arc::clone(&callback);
    let worker = thread::Builder::new()
        .name("pipit-clipboard-image".to_owned())
        .spawn(move || image_worker(receiver, worker_callback))
        .map_err(|error| format!("failed to start clipboard image worker thread: {error}"))?;
    let mut context: Box<WatchContext> = Box::new(WatchContext {
        callback,
        images: sender,
    });
    // SAFETY: The allocation remains stable for the entire timer lifetime.
    let handle = unsafe { pipit_watch((&raw mut *context).cast(), changed, changed_image) };
    if handle.is_null() {
        drop(context);
        let _ = worker.join();
        return Err("请允许 Pipit 访问粘贴板，再重新开启历史".into());
    }
    Ok(ClipboardWatcher {
        handle,
        context: Some(context),
        worker: Some(worker),
    })
}

fn transform(bytes: &[u8], seal: bool) -> Option<Vec<u8>> {
    let mut out = vec![0; bytes.len().checked_add(32)?];
    // SAFETY: Both buffers are live and disjoint; Swift checks the output capacity.
    let size = unsafe {
        pipit_protect(
            bytes.as_ptr(),
            bytes.len(),
            out.as_mut_ptr(),
            out.len(),
            seal,
        )
    };
    out.truncate(usize::try_from(size).ok()?);
    Some(out)
}
pub fn protect_bytes(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    transform(plaintext, true).ok_or_else(|| "无法使用登录钥匙串加密，未写入明文".into())
}
pub fn unprotect_bytes(ciphertext: &[u8]) -> Option<Vec<u8>> {
    transform(ciphertext, false)
}

extern "C" fn append_window(
    ctx: *mut c_void,
    id: isize,
    pid: i32,
    title: *const c_char,
    name: *const c_char,
) {
    // SAFETY: The snapshot vector is borrowed only for this synchronous call.
    let (items, title, name) = unsafe {
        (
            &mut *ctx.cast::<Vec<WindowInfo>>(),
            CStr::from_ptr(title),
            CStr::from_ptr(name),
        )
    };
    items.push(WindowInfo {
        hwnd: id,
        pid: pid as u32,
        title: title.to_string_lossy().into_owned(),
        process_name: name.to_string_lossy().into_owned(),
    });
}
pub fn list_windows(limit: usize) -> Vec<WindowInfo> {
    let mut items = Vec::new();
    if limit > 0 {
        // SAFETY: Swift never retains this pointer or calls the sink concurrently.
        unsafe { pipit_windows((&raw mut items).cast(), limit.min(500), append_window) };
    }
    items
}
pub fn window_access() -> bool {
    // SAFETY: Pure Accessibility trust query, no permission prompts.
    unsafe { pipit_ax_trusted() }
}
pub fn foreground_window() -> isize {
    // SAFETY: Returns a scalar PID, never a borrowed Cocoa object.
    unsafe { pipit_front() }
}
fn act(id: isize, operation: i32) -> Result<(), String> {
    // SAFETY: The opaque integer ID is looked up in the current bounded snapshot.
    match unsafe { pipit_window_action(id, operation) } {
        0 => Ok(()),
        2 => Err("请在系统设置 → 隐私与安全性 → 辅助功能中允许 Pipit，然后重新打开窗口管理".into()),
        3 => Err("此应用不支持该窗口大小或布局".into()),
        4 => Err("请先退出 macOS 全屏模式".into()),
        _ => Err("窗口已变化，请重新打开窗口管理".into()),
    }
}
pub fn focus_window(id: isize) -> Result<(), String> {
    act(id, 0)
}
pub fn maximize_window(id: isize) -> Result<(), String> {
    act(id, 1)
}
pub fn minimize_window(id: isize) -> Result<(), String> {
    act(id, 2)
}
pub fn restore_window(id: isize) -> Result<(), String> {
    act(id, 3)
}
pub fn snap_window_left(id: isize) -> Result<(), String> {
    act(id, 4)
}
pub fn snap_window_right(id: isize) -> Result<(), String> {
    act(id, 5)
}
pub fn snap_window_top_left(id: isize) -> Result<(), String> {
    act(id, 6)
}
pub fn snap_window_top_right(id: isize) -> Result<(), String> {
    act(id, 7)
}
pub fn center_window_on_monitor(id: isize) -> Result<(), String> {
    act(id, 8)
}
pub fn set_window_topmost(_id: isize, _topmost: bool) -> Result<(), String> {
    Err("macOS 暂不支持窗口置顶".into())
}

pub fn confirm(title: &str, message: &str) -> bool {
    let (Ok(title), Ok(message)) = (CString::new(title), CString::new(message)) else {
        return false;
    };
    // SAFETY: Both strings remain live for the synchronous modal dialog.
    unsafe { pipit_confirm(title.as_ptr(), message.as_ptr()) }
}
fn pick(title: &str, package: bool) -> Option<PathBuf> {
    let title = CString::new(title).ok()?;
    let mut buf = [0u8; 4096];
    // SAFETY: The panel copies a terminated path into this bounded buffer on success.
    if !unsafe { pipit_pick(title.as_ptr(), package, buf.as_mut_ptr().cast(), buf.len()) } {
        return None;
    }
    Some(PathBuf::from(
        CStr::from_bytes_until_nul(&buf).ok()?.to_str().ok()?,
    ))
}
pub fn pick_pipitpkg_file() -> Option<PathBuf> {
    pick("选择 Pipit 插件", true)
}
pub fn pick_text_file(title: &str) -> Option<PathBuf> {
    pick(title, false)
}
pub fn system_uses_light_theme() -> bool {
    // SAFETY: Only the resolved appearance flag crosses the ABI.
    unsafe { pipit_light() }
}

unsafe extern "C" {
    fn pipit_sample(values: *mut u64) -> bool;
    fn pipit_fd_count() -> u32;
}
pub fn mac_sample() -> Option<[u64; 6]> {
    let mut values = [0; 6];
    // SAFETY: pipit_sample writes exactly six UInt64 values on success.
    unsafe { pipit_sample(values.as_mut_ptr()) }.then_some(values)
}
pub fn mac_fd_count() -> u32 {
    // SAFETY: proc_pidinfo always queries this process.
    unsafe { pipit_fd_count() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard_image::{IMAGE_SINK_TOO_LARGE, IMAGE_SINK_UNSUPPORTED};

    #[test]
    fn image_job_enforces_the_raw_byte_bound_and_kind_flags() {
        let raw = [1_u8, 2, 3];
        match build_image_job(9, clipboard_image::IMAGE_SINK_PNG, raw.as_ptr(), raw.len()) {
            ImageJob::Png { sequence, bytes } => {
                assert_eq!(sequence, 9);
                assert_eq!(bytes, raw);
            }
            ImageJob::Skipped(_) => panic!("valid png bytes must build a png job"),
        }

        let max = vec![0_u8; clipboard_image::MAX_IMAGE_DECODE_BYTES];
        match build_image_job(1, clipboard_image::IMAGE_SINK_PNG, max.as_ptr(), max.len()) {
            ImageJob::Png { bytes, .. } => {
                assert_eq!(bytes.len(), clipboard_image::MAX_IMAGE_DECODE_BYTES);
            }
            ImageJob::Skipped(_) => panic!("48 MiB of raw bytes must be accepted"),
        }

        match build_image_job(
            9,
            clipboard_image::IMAGE_SINK_PNG,
            raw.as_ptr(),
            clipboard_image::MAX_IMAGE_DECODE_BYTES + 1,
        ) {
            ImageJob::Skipped(ClipboardSkipReason::TooLarge) => {}
            _ => panic!("oversized raw bytes must map to TooLarge before copying"),
        }

        match build_image_job(9, clipboard_image::IMAGE_SINK_PNG, std::ptr::null(), 0) {
            ImageJob::Skipped(ClipboardSkipReason::Unsupported) => {}
            _ => panic!("an empty payload must map to Unsupported"),
        }
        assert!(matches!(
            build_image_job(9, IMAGE_SINK_TOO_LARGE, std::ptr::null(), 0),
            ImageJob::Skipped(ClipboardSkipReason::TooLarge)
        ));
        assert!(matches!(
            build_image_job(9, IMAGE_SINK_UNSUPPORTED, std::ptr::null(), 0),
            ImageJob::Skipped(ClipboardSkipReason::Unsupported)
        ));
        assert!(matches!(
            build_image_job(9, 99, std::ptr::null(), 0),
            ImageJob::Skipped(ClipboardSkipReason::Unsupported)
        ));
    }

    #[test]
    fn image_worker_reports_skipped_events_without_touching_the_pasteboard() {
        let (sender, receiver) = mpsc::sync_channel::<ImageJob>(1);
        let received = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        let callback_fn: CallbackFn = Box::new(move |capture: ClipboardCapture| {
            sink.lock().unwrap().push(capture);
        });
        let callback: Callback = Arc::new(std::sync::Mutex::new(callback_fn));
        let worker = thread::spawn(move || image_worker(receiver, callback));
        sender
            .send(ImageJob::Png {
                sequence: 1,
                bytes: b"not a png".to_vec(),
            })
            .unwrap();
        sender
            .send(ImageJob::Skipped(ClipboardSkipReason::TooLarge))
            .unwrap();
        drop(sender);
        worker.join().unwrap();
        let events = received.lock().unwrap();
        assert_eq!(
            events.as_slice(),
            [
                ClipboardCapture::Skipped(ClipboardSkipReason::Unsupported),
                ClipboardCapture::Skipped(ClipboardSkipReason::TooLarge),
            ]
        );
    }
}
