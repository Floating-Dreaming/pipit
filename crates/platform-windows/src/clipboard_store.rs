//! Optional clipboard history storage.
//!
//! Entries are only written after explicit opt-in. The on-disk blob is plain
//! UTF-8 text with a small binary header, bounded in count and bytes, and
//! never logged.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 8] = b"PIPITC03";
const MAX_ENTRIES: usize = 100;
const MAX_TOTAL_BYTES: usize = 512 * 1024;
const MAX_ENTRY_BYTES: usize = 64 * 1024;
const FLAG_PINNED: u8 = 0x01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredClipboardEntry {
    pub text: String,
    pub captured_at: u64,
    pub pinned: bool,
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
    let mut output = Vec::new();
    output.extend_from_slice(MAGIC);
    let count_offset = output.len();
    output.extend_from_slice(&0u32.to_le_bytes());
    let mut total = 0usize;
    let mut kept = 0usize;
    for entry in entries.iter().take(MAX_ENTRIES) {
        let text = entry.text.as_bytes();
        if text.is_empty() || text.len() > MAX_ENTRY_BYTES {
            continue;
        }
        if total.saturating_add(text.len() + 13) > MAX_TOTAL_BYTES {
            break;
        }
        total += text.len() + 13;
        kept += 1;
        output.extend_from_slice(&(text.len() as u32).to_le_bytes());
        output.extend_from_slice(&entry.captured_at.to_le_bytes());
        output.push(if entry.pinned { FLAG_PINNED } else { 0 });
        output.extend_from_slice(text);
    }
    if kept == 0 {
        return Ok(Vec::new());
    }
    output[count_offset..count_offset + 4].copy_from_slice(&(kept as u32).to_le_bytes());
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
    let mut cursor = 12usize;
    let mut entries = Vec::with_capacity(count);
    let mut total = 0usize;
    for _ in 0..count {
        let length = u32::from_le_bytes(bytes.get(cursor..cursor.checked_add(4)?)?.try_into().ok()?)
            as usize;
        cursor += 4;
        let captured_at =
            u64::from_le_bytes(bytes.get(cursor..cursor.checked_add(8)?)?.try_into().ok()?);
        cursor += 8;
        let flags = *bytes.get(cursor)?;
        cursor += 1;
        if length == 0 || length > MAX_ENTRY_BYTES {
            return None;
        }
        let text = std::str::from_utf8(bytes.get(cursor..cursor.checked_add(length)?)?)
            .ok()?
            .to_owned();
        cursor += length;
        total = total.saturating_add(length);
        if total > MAX_TOTAL_BYTES {
            return None;
        }
        entries.push(StoredClipboardEntry {
            text,
            captured_at,
            pinned: flags & FLAG_PINNED != 0,
        });
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_store_round_trips_entries_order_and_pinned_flags() {
        let entries = vec![
            StoredClipboardEntry {
                text: "first entry".into(),
                captured_at: 10,
                pinned: true,
            },
            StoredClipboardEntry {
                text: "第二条 entry".into(),
                captured_at: 20,
                pinned: false,
            },
        ];
        let encoded = encode(&entries).expect("entries should encode");
        assert!(encoded.starts_with(MAGIC));
        // Plain UTF-8 text is stored as-is; there is no encryption layer.
        assert!(encoded.windows(11).any(|window| window == b"first entry"));
        assert_eq!(decode(&encoded), Some(entries));
    }

    #[test]
    fn decoding_rejects_bad_magic_absurd_count_and_old_encrypted_store() {
        assert!(decode(b"not-magic").is_none());
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&(MAX_ENTRIES as u32 + 1).to_le_bytes());
        assert!(decode(&bytes).is_none());

        let mut legacy = b"PIPITC02".to_vec();
        legacy.extend_from_slice(&1u32.to_le_bytes());
        legacy.extend_from_slice(&[0u8; 32]);
        assert!(decode(&legacy).is_none());
    }

    #[test]
    fn text_is_bounded_before_framing() {
        let oversized = vec![StoredClipboardEntry {
            text: "x".repeat(MAX_ENTRY_BYTES + 1),
            captured_at: 1,
            pinned: false,
        }];
        assert_eq!(encode(&oversized).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn decoding_rejects_truncated_payload() {
        let entries = vec![StoredClipboardEntry {
            text: "hello".into(),
            captured_at: 7,
            pinned: false,
        }];
        let encoded = encode(&entries).unwrap();
        assert!(decode(&encoded[..encoded.len() - 1]).is_none());
    }
}
