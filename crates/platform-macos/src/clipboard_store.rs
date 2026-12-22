//! Optional encrypted clipboard history storage.
//!
//! Entries are written only after explicit opt-in. The on-disk blob is
//! protected by a Keychain-backed key and bounded in count and bytes.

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
    pipit_platform_api::paths::current().map(|paths| paths.clipboard_store_file())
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
        return Err("the Pipit data directory is unavailable".to_owned());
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

    let protected = crate::dpapi::protect_bytes(&plaintext)?;
    let mut output = Vec::with_capacity(MAGIC.len() + 4 + protected.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&(kept as u32).to_le_bytes());
    output.extend_from_slice(&protected);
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
    let plaintext = crate::dpapi::unprotect_bytes(&bytes[12..])?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_rejects_bad_magic_and_absurd_count() {
        assert!(decode(b"not-magic").is_none());
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&(MAX_ENTRIES as u32 + 1).to_le_bytes());
        assert!(decode(&bytes).is_none());
    }
}
