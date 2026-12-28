//! C ABI boundary for the statically linked AppKit and Accessibility adapters.
use crate::{clipboard::ClipboardText, icons::IconRaster, windows_shell::WindowInfo};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
};

type TextSink = extern "C" fn(*mut c_void, isize, *const c_char);
type WindowSink = extern "C" fn(*mut c_void, isize, i32, *const c_char, *const c_char);
unsafe extern "C" {
    fn pipit_icon(path: *const c_char, pixels: *mut u8, side: usize) -> bool;
    fn pipit_watch(context: *mut c_void, sink: TextSink) -> *mut c_void;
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

type Callback = Box<dyn Fn(ClipboardText) + Send>;
pub struct ClipboardWatcher {
    handle: *mut c_void,
    _context: Box<Callback>,
}
impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        // SAFETY: The non-Send guard invalidates the main run-loop timer before
        // the callback allocation is released. Swift owns the opaque handle.
        unsafe {
            pipit_unwatch(self.handle);
        }
    }
}
extern "C" fn changed(context: *mut c_void, sequence: isize, text: *const c_char) {
    // SAFETY: Swift invokes synchronously on the main thread with a live
    // context and a temporary NUL-terminated UTF-8 string.
    let (callback, text) = unsafe { (&*context.cast::<Callback>(), CStr::from_ptr(text)) };
    if let Ok(text) = text.to_str() {
        // A panic must never unwind across the Swift run-loop callback.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(ClipboardText {
                sequence: sequence as u64,
                text: text.to_owned(),
            });
        }));
    }
}
pub fn start(
    callback: impl Fn(ClipboardText) + Send + 'static,
) -> Result<ClipboardWatcher, String> {
    let mut context: Box<Callback> = Box::new(Box::new(callback));
    // SAFETY: The allocation remains stable for the entire timer lifetime.
    let handle = unsafe { pipit_watch((&raw mut *context).cast(), changed) };
    if handle.is_null() {
        return Err("请允许 Pipit 访问粘贴板，再重新开启历史".into());
    }
    Ok(ClipboardWatcher {
        handle,
        _context: context,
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
