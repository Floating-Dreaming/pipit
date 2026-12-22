//! Windows login auto-start registration through
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! Earlier installer versions created a Startup-folder shortcut. Disabling
//! auto-start also removes that legacy shortcut when present.

use std::path::Path;

pub const RUN_VALUE_NAME: &str = "Pipit";

pub fn format_windows_run_command(exe_path: &Path) -> String {
    format!("\"{}\" --hidden", exe_path.display())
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
            Err(format!(
                "failed to open the auto-start key (error {status})"
            ))
        }
    }

    pub fn is_auto_start_enabled() -> bool {
        if let Ok(hkey) = open_run_key(KEY_QUERY_VALUE) {
            let value_name = wide_null(RUN_VALUE_NAME);
            let mut value_type: u32 = 0;
            let mut data_len: u32 = 0;
            // SAFETY: Valid open key handle and NUL-terminated UTF-16 name; null data pointer
            // queries existence and length.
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
        legacy_startup_shortcut_path().is_some_and(|path| path.exists())
    }

    pub fn set_auto_start_enabled(enabled: bool) -> Result<(), String> {
        let hkey = open_run_key(KEY_SET_VALUE)?;
        let value_name = wide_null(RUN_VALUE_NAME);
        let result = if enabled {
            let exe = env::current_exe()
                .map_err(|error| format!("failed to resolve the current executable: {error}"))?;
            let command = format_windows_run_command(&exe);
            let data = wide_null(&command);
            let byte_len = (data.len() * std::mem::size_of::<u16>()) as u32;
            // SAFETY: Valid key handle, NUL-terminated name, and UTF-16 buffer matching byte_len.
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
                Err(format!("failed to enable auto-start (error {status})"))
            }
        } else {
            // SAFETY: Valid key handle and NUL-terminated name. Missing value is success.
            let status = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
            if status == ERROR_SUCCESS || status == 2 {
                if let Some(shortcut) = legacy_startup_shortcut_path()
                    && shortcut.exists()
                {
                    let _ = fs::remove_file(shortcut);
                }
                Ok(())
            } else {
                Err(format!("failed to disable auto-start (error {status})"))
            }
        };
        // SAFETY: `hkey` was returned by RegOpenKeyExW.
        unsafe {
            RegCloseKey(hkey);
        }
        result
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn is_auto_start_enabled() -> bool {
        false
    }

    pub fn set_auto_start_enabled(_enabled: bool) -> Result<(), String> {
        Err("auto-start is only available on Windows".to_owned())
    }
}

pub use platform::{is_auto_start_enabled, set_auto_start_enabled};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_run_command() {
        let command = format_windows_run_command(Path::new(r"C:\Users\Test\Pipit\pipit.exe"));
        assert_eq!(command, r#""C:\Users\Test\Pipit\pipit.exe" --hidden"#);
    }
}
