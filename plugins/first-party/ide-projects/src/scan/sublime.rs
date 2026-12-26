//! Sublime Text session discovery.

use crate::providers::providers;
use crate::sublime_session::{self, ParsedArray, SUBLIME_MAX_ENTRIES};
use crate::{EntryMetadata, ProjectHost};

use super::diagnostics::{HostErrorKind, ScanDiagnostics, classify_host_error};
use super::paths::normalize_sublime_session_path;
use super::{CandidateGroup, LoadedSource, ProjectEntryKind};

pub(super) const SUBLIME_WINDOWS_ST4: &str = "~/AppData/Roaming/Sublime Text";
pub(super) const SUBLIME_WINDOWS_ST3: &str = "~/AppData/Roaming/Sublime Text 3";
pub(super) const SUBLIME_MACOS_ST4: &str = "~/Library/Application Support/Sublime Text";
pub(super) const SUBLIME_MACOS_ST3: &str = "~/Library/Application Support/Sublime Text 3";
pub(super) const SUBLIME_SESSION_RELATIVE: &str = "Local/Session.sublime_session";
pub(super) const SUBLIME_HEAD_BYTES: u64 = 64 * 1024;
pub(super) const SUBLIME_TAIL_BYTES: u64 = 1024 * 1024;
pub(super) const SUBLIME_READ_CHUNK: u32 = 256 * 1024;

pub(super) struct SessionWindows {
    head: Vec<u8>,
    tail: Vec<u8>,
}

pub(super) fn read_file_range_bounded(
    host: &impl ProjectHost,
    path: &str,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, String> {
    let end = offset.saturating_add(len);
    let mut position = offset;
    let mut bytes = Vec::new();
    let capacity = usize::try_from(len.min(SUBLIME_HEAD_BYTES + SUBLIME_TAIL_BYTES)).unwrap_or(0);
    bytes.reserve(capacity);
    while position < end {
        let remaining = end - position;
        let want = remaining.min(u64::from(SUBLIME_READ_CHUNK)) as u32;
        let chunk = host.read_file_range(path, position, want)?;
        if chunk.is_empty() {
            break;
        }
        let remaining_usize = usize::try_from(remaining).unwrap_or(usize::MAX);
        let take = chunk.len().min(remaining_usize);
        bytes.extend_from_slice(&chunk[..take]);
        position += take as u64;
    }
    Ok(bytes)
}

pub(super) fn read_sublime_windows(
    host: &impl ProjectHost,
    path: &str,
    len: u64,
) -> Result<SessionWindows, String> {
    if len <= SUBLIME_HEAD_BYTES + SUBLIME_TAIL_BYTES {
        let all = read_file_range_bounded(host, path, 0, len)?;
        if all.len() as u64 != len {
            return Err("read file failed: truncated".to_owned());
        }
        let head_len = all.len().min(SUBLIME_HEAD_BYTES as usize);
        let tail_start = all.len().saturating_sub(SUBLIME_TAIL_BYTES as usize);
        return Ok(SessionWindows {
            head: all[..head_len].to_vec(),
            tail: all[tail_start..].to_vec(),
        });
    }
    let head = read_file_range_bounded(host, path, 0, SUBLIME_HEAD_BYTES)?;
    if head.len() as u64 != SUBLIME_HEAD_BYTES {
        return Err("read file failed: truncated".to_owned());
    }
    let tail_start = len - SUBLIME_TAIL_BYTES;
    let tail = read_file_range_bounded(host, path, tail_start, SUBLIME_TAIL_BYTES)?;
    if tail.len() as u64 != SUBLIME_TAIL_BYTES {
        return Err("read file failed: truncated".to_owned());
    }
    Ok(SessionWindows { head, tail })
}

pub(super) fn select_sublime_session(
    host: &impl ProjectHost,
    st4_directory: &str,
    st3_directory: &str,
) -> Option<String> {
    let session = |directory: &str| format!("{directory}/{SUBLIME_SESSION_RELATIVE}");
    if matches!(host.metadata(st4_directory), EntryMetadata::Directory) {
        return Some(session(st4_directory));
    }
    if matches!(host.metadata(st3_directory), EntryMetadata::Directory) {
        return Some(session(st3_directory));
    }
    None
}

pub(super) fn sublime_platform_directories(windows: bool) -> (&'static str, &'static str, bool) {
    if windows {
        (SUBLIME_WINDOWS_ST4, SUBLIME_WINDOWS_ST3, true)
    } else {
        (SUBLIME_MACOS_ST4, SUBLIME_MACOS_ST3, false)
    }
}

pub(super) fn load_sublime_source(host: &impl ProjectHost) -> LoadedSource {
    let (st4, st3, windows_style) = sublime_platform_directories(cfg!(windows));
    load_sublime_pair(host, st4, st3, windows_style)
}

pub(super) fn load_sublime_pair(
    host: &impl ProjectHost,
    st4_directory: &str,
    st3_directory: &str,
    windows_style: bool,
) -> LoadedSource {
    let provider = providers()
        .find(|provider| provider.id == "sublime")
        .expect("sublime provider");
    let mut diagnostics = ScanDiagnostics::default();
    let mut candidates = Vec::new();
    let Some(session_path) = select_sublime_session(host, st4_directory, st3_directory) else {
        return LoadedSource {
            candidates,
            diagnostics,
        };
    };
    let len = match host.metadata(&session_path) {
        EntryMetadata::File { len } => len,
        EntryMetadata::Missing => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_missing);
            return LoadedSource {
                candidates,
                diagnostics,
            };
        }
        EntryMetadata::Denied => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_denied);
            return LoadedSource {
                candidates,
                diagnostics,
            };
        }
        EntryMetadata::Directory | EntryMetadata::Other => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_corrupt);
            return LoadedSource {
                candidates,
                diagnostics,
            };
        }
    };
    if len == 0 {
        ScanDiagnostics::inc(&mut diagnostics.sublime_corrupt);
        return LoadedSource {
            candidates,
            diagnostics,
        };
    }
    let windows = match read_sublime_windows(host, &session_path, len) {
        Ok(windows) => windows,
        Err(error) => {
            match classify_host_error(&error) {
                HostErrorKind::Missing => ScanDiagnostics::inc(&mut diagnostics.sublime_missing),
                HostErrorKind::Denied => ScanDiagnostics::inc(&mut diagnostics.sublime_denied),
                HostErrorKind::Other => ScanDiagnostics::inc(&mut diagnostics.sublime_read_errors),
            }
            return LoadedSource {
                candidates,
                diagnostics,
            };
        }
    };
    ScanDiagnostics::inc(&mut diagnostics.sublime_ok);

    let folder_history = match sublime_session::extract_folder_history(&windows.head) {
        ParsedArray::Values(values) => values,
        ParsedArray::MissingKey | ParsedArray::Unsupported => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_unsupported);
            Vec::new()
        }
        ParsedArray::Truncated => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_truncated);
            Vec::new()
        }
        ParsedArray::Corrupt => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_corrupt);
            Vec::new()
        }
    };
    let recent_workspaces = match sublime_session::extract_recent_workspaces(&windows.tail) {
        ParsedArray::Values(values) => values,
        ParsedArray::MissingKey | ParsedArray::Unsupported => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_unsupported);
            Vec::new()
        }
        ParsedArray::Truncated => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_truncated);
            Vec::new()
        }
        ParsedArray::Corrupt => {
            ScanDiagnostics::inc(&mut diagnostics.sublime_corrupt);
            Vec::new()
        }
    };

    for (index, raw) in recent_workspaces
        .iter()
        .take(SUBLIME_MAX_ENTRIES)
        .enumerate()
    {
        let Some(path) = normalize_sublime_session_path(raw, windows_style) else {
            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
            ScanDiagnostics::inc(&mut diagnostics.sublime_rejected);
            continue;
        };
        let lower = path.to_ascii_lowercase();
        let project_path = if lower.ends_with(".sublime-project") {
            path
        } else if lower.ends_with(".sublime-workspace") {
            let stem = &path[..path.len() - ".sublime-workspace".len()];
            if stem.is_empty() {
                ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
                ScanDiagnostics::inc(&mut diagnostics.sublime_rejected);
                continue;
            }
            format!("{stem}.sublime-project")
        } else {
            continue;
        };
        candidates.push(CandidateGroup::single(
            provider,
            project_path,
            ProjectEntryKind::SublimeProject,
            provider.label.to_owned(),
            1,
            u16::try_from(index).ok(),
        ));
    }

    for (index, raw) in folder_history.iter().take(SUBLIME_MAX_ENTRIES).enumerate() {
        let Some(path) = normalize_sublime_session_path(raw, windows_style) else {
            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
            ScanDiagnostics::inc(&mut diagnostics.sublime_rejected);
            continue;
        };
        let recent_order = u16::try_from(SUBLIME_MAX_ENTRIES + index).ok();
        candidates.push(CandidateGroup::single(
            provider,
            path,
            ProjectEntryKind::Directory,
            provider.label.to_owned(),
            1,
            recent_order,
        ));
    }

    LoadedSource {
        candidates,
        diagnostics,
    }
}
