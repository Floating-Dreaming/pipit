//! Cross-platform login auto-start registration.
//!
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `"Pipit"`
//!   launching `"\"<exe>\" --hidden"`. Also detects and cleans up legacy Startup
//!   folder `Pipit.lnk` shortcuts created by earlier installer runs.
//! - macOS: `~/Library/LaunchAgents/com.pipit.launcher.plist` with `RunAtLoad`.

use std::path::Path;

pub const RUN_VALUE_NAME: &str = "Pipit";
pub const MACOS_LAUNCH_AGENT_LABEL: &str = "com.pipit.launcher";

pub fn format_windows_run_command(exe_path: &Path) -> String {
    format!("\"{}\" --hidden", exe_path.display())
}

pub fn render_macos_launch_agent_plist(exe_path: &Path) -> String {
    let escaped = xml_escape(&exe_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MACOS_LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(windows)]
mod platform {
    use std::{env, fs, path::PathBuf, ptr::null_mut};

    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
            RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    };

    use super::{RUN_VALUE_NAME, format_windows_run_command};

    const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn legacy_startup_shortcut_path() -> Option<PathBuf> {
        let app_data = env::var_os("APPDATA")?;
        Some(
            PathBuf::from(app_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup")
                .join("Pipit.lnk"),
        )
    }

    fn open_run_key(access: u32) -> Result<HKEY, String> {
        let key_path = wide_null(RUN_KEY_PATH);
        let mut hkey: HKEY = null_mut();
        // SAFETY: `key_path` is NUL-terminated UTF-16 and `hkey` is a valid out pointer.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key_path.as_ptr(), 0, access, &mut hkey) };
        if status == ERROR_SUCCESS {
            Ok(hkey)
        } else {
            Err(format!("无法打开开机自启注册表项 (error {status})"))
        }
    }

    pub fn is_auto_start_enabled() -> bool {
        if let Ok(hkey) = open_run_key(KEY_QUERY_VALUE) {
            let value_name = wide_null(RUN_VALUE_NAME);
            let mut value_type: u32 = 0;
            let mut data_len: u32 = 0;
            // SAFETY: Valid open key handle and NUL-terminated UTF-16 name; null data pointer queries existence/length.
            let status = unsafe {
                RegQueryValueExW(
                    hkey,
                    value_name.as_ptr(),
                    null_mut(),
                    &mut value_type,
                    null_mut(),
                    &mut data_len,
                )
            };
            // SAFETY: `hkey` was returned by RegOpenKeyExW.
            unsafe {
                RegCloseKey(hkey);
            }
            if status == ERROR_SUCCESS && data_len > 0 {
                return true;
            }
        }
        legacy_startup_shortcut_path().is_some_and(|p| p.exists())
    }

    pub fn set_auto_start_enabled(enabled: bool) -> Result<(), String> {
        let hkey = open_run_key(KEY_SET_VALUE)?;
        let value_name = wide_null(RUN_VALUE_NAME);
        let result = if enabled {
            let exe = env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
            let command = format_windows_run_command(&exe);
            let data = wide_null(&command);
            let byte_len = (data.len() * std::mem::size_of::<u16>()) as u32;
            // SAFETY: Valid key handle, NUL-terminated name, and UTF-16 buffer matching `byte_len`.
            let status = unsafe {
                RegSetValueExW(
                    hkey,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr().cast::<u8>(),
                    byte_len,
                )
            };
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("写入开机自启注册表失败 (error {status})"))
            }
        } else {
            // SAFETY: Valid key handle and NUL-terminated name. Missing value is treated as success.
            let status = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
            if status == ERROR_SUCCESS || status == 2 {
                if let Some(shortcut) = legacy_startup_shortcut_path()
                    && shortcut.exists()
                {
                    let _ = fs::remove_file(shortcut);
                }
                Ok(())
            } else {
                Err(format!("删除开机自启注册表项失败 (error {status})"))
            }
        };
        // SAFETY: `hkey` was returned by RegOpenKeyExW.
        unsafe {
            RegCloseKey(hkey);
        }
        result
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::{env, fs, path::PathBuf};

    use super::{MACOS_LAUNCH_AGENT_LABEL, render_macos_launch_agent_plist};

    fn plist_path() -> Option<PathBuf> {
        let home = env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join(format!("{MACOS_LAUNCH_AGENT_LABEL}.plist")),
        )
    }

    pub fn is_auto_start_enabled() -> bool {
        plist_path().is_some_and(|p| p.exists())
    }

    pub fn set_auto_start_enabled(enabled: bool) -> Result<(), String> {
        let path = plist_path().ok_or_else(|| "无法定位 ~/Library/LaunchAgents".to_owned())?;
        if enabled {
            let exe = env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("创建 LaunchAgents 目录失败: {e}"))?;
            }
            fs::write(&path, render_macos_launch_agent_plist(&exe))
                .map_err(|e| format!("写入 LaunchAgent 配置失败: {e}"))?;
            Ok(())
        } else {
            match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("移除 LaunchAgent 配置失败: {e}")),
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub fn is_auto_start_enabled() -> bool {
        false
    }

    pub fn set_auto_start_enabled(_enabled: bool) -> Result<(), String> {
        Err("当前平台暂不支持开机自启配置".to_owned())
    }
}

pub use platform::{is_auto_start_enabled, set_auto_start_enabled};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_run_command_and_macos_plist() {
        let cmd = format_windows_run_command(Path::new(r"C:\Users\Test\Pipit\pipit.exe"));
        assert_eq!(cmd, r#""C:\Users\Test\Pipit\pipit.exe" --hidden"#);

        let plist = render_macos_launch_agent_plist(Path::new("/Applications/Pipit.app/pipit"));
        assert!(plist.contains("com.pipit.launcher"));
        assert!(plist.contains("<string>/Applications/Pipit.app/pipit</string>"));
        assert!(plist.contains("<string>--hidden</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }
}
