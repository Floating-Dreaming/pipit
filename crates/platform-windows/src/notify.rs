//! Lightweight non-blocking host notifications.
//!
//! Uses a short-lived background Win32 message-only tray balloon notification
//! on Windows so the UI thread never blocks and no persistent icon is left behind.

#[cfg(windows)]
mod platform {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, HWND_MESSAGE, IDI_INFORMATION, LoadIconW,
            },
        },
    };

    fn copy_wide(dst: &mut [u16], src: &str) {
        let mut i = 0;
        for ch in src.encode_utf16() {
            if i + 1 >= dst.len() {
                break;
            }
            dst[i] = ch;
            i += 1;
        }
        dst[i] = 0;
    }

    pub fn show_notification(title: &str, body: &str) -> Result<(), String> {
        let title = title.trim().to_owned();
        let body = body.trim().to_owned();
        if title.is_empty() && body.is_empty() {
            return Ok(());
        }
        let _ = std::thread::Builder::new()
            .name("pipit-notify".to_owned())
            .spawn(move || {
                let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
                // SAFETY: `GetModuleHandleW(null())` returns the current module handle; `class_name` is built-in.
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        null(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        null_mut(),
                        GetModuleHandleW(null()),
                        null(),
                    )
                };
                if hwnd.is_null() {
                    return;
                }
                let mut nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 0x5049,
                    uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
                    // SAFETY: Standard system icon ID; null instance is valid.
                    hIcon: unsafe { LoadIconW(null_mut(), IDI_INFORMATION) },
                    dwInfoFlags: NIIF_INFO,
                    ..Default::default()
                };
                copy_wide(&mut nid.szTip, "Pipit");
                copy_wide(
                    &mut nid.szInfoTitle,
                    if title.is_empty() { "Pipit" } else { &title },
                );
                copy_wide(&mut nid.szInfo, &body);
                // SAFETY: `nid` is fully initialized with valid `cbSize` and NUL-terminated wide buffers.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                }
                std::thread::sleep(std::time::Duration::from_secs(4));
                // SAFETY: Removing the icon we just added and destroying the message-only window.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    let _ = DestroyWindow(hwnd);
                }
            });
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    pub fn show_notification(title: &str, body: &str) -> Result<(), String> {
        let escaped_title = title.replace('\\', "\\\\").replace('"', "\\\"");
        let escaped_body = body.replace('\\', "\\\\").replace('"', "\\\"");
        let script =
            format!("display notification \"{escaped_body}\" with title \"{escaped_title}\"");
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .spawn();
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub fn show_notification(_title: &str, _body: &str) -> Result<(), String> {
        Ok(())
    }
}

pub use platform::show_notification;
