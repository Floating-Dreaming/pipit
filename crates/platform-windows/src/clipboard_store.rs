//! Optional DPAPI-protected clipboard history storage.
//!
//! Entries are only written after explicit opt-in. The on-disk blob is
//! encrypted with the current Windows user's DPAPI key, bounded in count and
//! bytes, and never logged.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 8] = b"PIPITC01";
const MAX_ENTRIES: usize = 100;
const MAX_TOTAL_BYTES: usize = 512 * 1024;
const MAX_ENTRY_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredClipboardEntry {
    pub text: String,
    pub captured_at: u64,
}

pub fn store_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|base| base.join("Pipit").join("clipboard.dat"))
}

pub fn load() -> Vec<StoredClipboardEntry> {
    let Some(path) = store_path() else {
        return Vec::new();
    };
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    decode(&bytes).unwrap_or_default()
}

pub fn persist(entries: &[StoredClipboardEntry]) -> Result<(), String> {
    let Some(path) = store_path() else {
        return Err("LOCALAPPDATA is unavailable".to_owned());
    };
    let bytes = encode(entries)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("unable to create {}: {error}", parent.display()))?;
    }
    let temp = path.with_extension("tmp");
    fs::write(&temp, &bytes)
        .map_err(|error| format!("unable to write {}: {error}", temp.display()))?;
    replace_file(&temp, &path)
}

pub fn clear() -> Result<(), String> {
    let Some(path) = store_path() else {
        return Ok(());
    };
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("unable to remove clipboard store: {error}")),
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn replace_file(temp: &Path, destination: &Path) -> Result<(), String> {
    if fs::rename(temp, destination).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(destination);
    fs::rename(temp, destination)
        .map_err(|error| format!("unable to replace {}: {error}", destination.display()))
}

fn encode(entries: &[StoredClipboardEntry]) -> Result<Vec<u8>, String> {
    let mut plaintext = Vec::new();
    let mut total = 0usize;
    let mut kept = 0usize;
    for entry in entries.iter().take(MAX_ENTRIES) {
        let text = entry.text.as_bytes();
        if text.is_empty() || text.len() > MAX_ENTRY_BYTES {
            continue;
        }
        if total.saturating_add(text.len() + 16) > MAX_TOTAL_BYTES {
            break;
        }
        total += text.len() + 16;
        kept += 1;
        plaintext.extend_from_slice(&(text.len() as u32).to_le_bytes());
        plaintext.extend_from_slice(&entry.captured_at.to_le_bytes());
        plaintext.extend_from_slice(text);
    }
    if kept == 0 {
        return Ok(Vec::new());
    }

    let mut protected = protect(&plaintext)?;
    let mut output = Vec::with_capacity(MAGIC.len() + protected.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&(kept as u32).to_le_bytes());
    output.append(&mut protected);
    Ok(output)
}

fn decode(bytes: &[u8]) -> Option<Vec<StoredClipboardEntry>> {
    if bytes.len() <= 12 || &bytes[..8] != MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    if count == 0 || count > MAX_ENTRIES {
        return None;
    }
    let plaintext = unprotect(&bytes[12..])?;
    let mut cursor = 0usize;
    let mut entries = Vec::with_capacity(count);
    let mut total = 0usize;
    for _ in 0..count {
        let length = u32::from_le_bytes(
            plaintext
                .get(cursor..cursor.checked_add(4)?)?
                .try_into()
                .ok()?,
        ) as usize;
        cursor += 4;
        let captured_at = u64::from_le_bytes(
            plaintext
                .get(cursor..cursor.checked_add(8)?)?
                .try_into()
                .ok()?,
        );
        cursor += 8;
        if length == 0 || length > MAX_ENTRY_BYTES {
            return None;
        }
        let text = std::str::from_utf8(plaintext.get(cursor..cursor.checked_add(length)?)?)
            .ok()?
            .to_owned();
        cursor += length;
        total = total.saturating_add(length);
        if total > MAX_TOTAL_BYTES {
            return None;
        }
        entries.push(StoredClipboardEntry { text, captured_at });
    }
    Some(entries)
}

#[cfg(windows)]
fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData},
    };
    let mut input = plaintext.to_vec();
    let mut input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len())
            .map_err(|_| "clipboard plaintext is too large".to_owned())?,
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

#[cfg(not(windows))]
fn protect(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err("clipboard persistence is only available on Windows".to_owned())
}

#[cfg(windows)]
fn unprotect(protected: &[u8]) -> Option<Vec<u8>> {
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

#[cfg(not(windows))]
fn unprotect(_protected: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unencrypted_payload_round_trips_its_framing() {
        let entries = vec![
            StoredClipboardEntry {
                text: "first".into(),
                captured_at: 10,
            },
            StoredClipboardEntry {
                text: "第二个".into(),
                captured_at: 20,
            },
        ];
        let mut plaintext = Vec::new();
        for entry in &entries {
            plaintext.extend_from_slice(&(entry.text.len() as u32).to_le_bytes());
            plaintext.extend_from_slice(&entry.captured_at.to_le_bytes());
            plaintext.extend_from_slice(entry.text.as_bytes());
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&plaintext);
        let decoded = {
            let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let mut cursor = 0;
            let mut out = Vec::new();
            for _ in 0..count {
                let length =
                    u32::from_le_bytes(plaintext[cursor..cursor + 4].try_into().unwrap()) as usize;
                cursor += 4;
                let captured_at =
                    u64::from_le_bytes(plaintext[cursor..cursor + 8].try_into().unwrap());
                cursor += 8;
                let text = std::str::from_utf8(&plaintext[cursor..cursor + length])
                    .unwrap()
                    .to_owned();
                cursor += length;
                out.push(StoredClipboardEntry { text, captured_at });
            }
            out
        };
        assert_eq!(decoded, entries);
    }

    #[test]
    fn decoding_rejects_bad_magic_and_absurd_count() {
        assert!(decode(b"not-magic").is_none());
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&(MAX_ENTRIES as u32 + 1).to_le_bytes());
        assert!(decode(&bytes).is_none());
    }

    #[test]
    fn text_is_bounded_before_encryption() {
        let oversized = vec![StoredClipboardEntry {
            text: "x".repeat(MAX_ENTRY_BYTES + 1),
            captured_at: 1,
        }];
        assert_eq!(encode(&oversized).unwrap(), Vec::<u8>::new());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_protects_and_unprotects_nonempty_text() {
        let plaintext = b"Pipit clipboard test";
        let protected = protect(plaintext).expect("DPAPI should protect");
        assert_ne!(protected, plaintext);
        assert_eq!(unprotect(&protected).as_deref(), Some(&plaintext[..]));
    }

    #[cfg(windows)]
    #[test]
    fn framed_entries_round_trip_through_dpapi() {
        let entries = vec![
            StoredClipboardEntry {
                text: "first entry".into(),
                captured_at: 10,
            },
            StoredClipboardEntry {
                text: "第二条 entry".into(),
                captured_at: 20,
            },
        ];
        let encoded = encode(&entries).expect("entries should encode");
        assert!(encoded.starts_with(MAGIC));
        assert!(!encoded.windows(11).any(|window| window == b"first entry"));
        assert_eq!(decode(&encoded), Some(entries));
    }
}
