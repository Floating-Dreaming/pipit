//! Current-user protection via Windows DPAPI or macOS Keychain and CryptoKit.
//!
//! Used by both opt-in clipboard persistence and plugin secret storage.
//! Plaintext secrets are never logged.

#[cfg(target_os = "macos")]
pub use crate::macos::{protect_bytes, unprotect_bytes};

#[cfg(windows)]
pub fn protect_bytes(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData},
    };
    let mut input = plaintext.to_vec();
    let mut input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len())
            .map_err(|_| "DPAPI plaintext is too large".to_owned())?,
        pbData: input.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input_blob` points to a live buffer for the duration of the
    // call. No description, entropy, prompt, or reserved pointer is supplied.
    let ok = unsafe {
        CryptProtectData(
            &raw mut input_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    };
    if ok == 0 {
        return Err("CryptProtectData failed".to_owned());
    }
    if output.pbData.is_null() {
        return Err("CryptProtectData returned a null buffer".to_owned());
    }
    // SAFETY: On success DPAPI returned a buffer of `cbData` bytes allocated
    // with LocalAlloc. It is copied once and then freed exactly once.
    let protected = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let copy = slice.to_vec();
        let _ = LocalFree(output.pbData as *mut std::ffi::c_void);
        copy
    };
    Ok(protected)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn protect_bytes(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err("DPAPI protection is only available on Windows".to_owned())
}

#[cfg(windows)]
pub fn unprotect_bytes(protected: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
        },
    };
    let mut input = protected.to_vec();
    let mut input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).ok()?,
        pbData: input.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: The input blob points to a live buffer. Output is zeroed and
    // receives an optional DPAPI-owned allocation on success.
    let ok = unsafe {
        CryptUnprotectData(
            &raw mut input_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return None;
    }
    // SAFETY: DPAPI returned a buffer of `cbData` bytes; it is copied and
    // released once with LocalFree.
    let plaintext = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let copy = slice.to_vec();
        let _ = LocalFree(output.pbData as *mut std::ffi::c_void);
        copy
    };
    Some(plaintext)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn unprotect_bytes(_protected: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn dpapi_round_trips_secret_bytes() {
        let secret = b"pipit-secret-token-value";
        let encrypted = super::protect_bytes(secret).expect("protect should succeed");
        assert_ne!(encrypted, secret);
        assert_eq!(
            super::unprotect_bytes(&encrypted).as_deref(),
            Some(&secret[..])
        );
    }
}
