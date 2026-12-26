//! Zed recent-workspace database discovery.

use std::path::Path;

use crate::ProjectHost;
use crate::providers::providers;
use crate::zed_db::{self, ParsedPathList, ZedReadOutcome};

use super::diagnostics::{HostErrorKind, ScanDiagnostics, classify_host_error};
use super::paths::validate_local_project_path;
use super::{CandidateGroup, CandidatePath, LoadedSource, ProjectEntryKind};

pub(super) const ZED_WINDOWS_DATABASE: &str = "~/AppData/Local/Zed/db/0-stable/db.sqlite";
pub(super) const ZED_MACOS_DATABASE: &str =
    "~/Library/Application Support/Zed/db/0-stable/db.sqlite";

pub(super) fn zed_database_path_for_platform(windows: bool) -> &'static str {
    if windows {
        ZED_WINDOWS_DATABASE
    } else {
        ZED_MACOS_DATABASE
    }
}

pub(super) fn load_zed_source(host: &impl ProjectHost) -> LoadedSource {
    let provider = providers()
        .find(|provider| provider.id == "zed")
        .expect("zed provider");
    let mut diagnostics = ScanDiagnostics::default();
    let mut candidates = Vec::new();
    if !host.path_service_available() {
        return LoadedSource {
            candidates,
            diagnostics,
        };
    }
    let resolved = match host.resolve_read_path(zed_database_path_for_platform(cfg!(windows))) {
        Ok(path) => path,
        Err(error) => {
            match classify_host_error(&error) {
                HostErrorKind::Missing => ScanDiagnostics::inc(&mut diagnostics.zed_missing),
                HostErrorKind::Denied | HostErrorKind::Other => {
                    ScanDiagnostics::inc(&mut diagnostics.zed_denied)
                }
            }
            return LoadedSource {
                candidates,
                diagnostics,
            };
        }
    };
    match zed_db::read_recent_workspaces(Path::new(&resolved)) {
        ZedReadOutcome::Rows(rows) => {
            ScanDiagnostics::inc(&mut diagnostics.zed_ok);
            for (row_index, row) in rows.iter().enumerate() {
                let listed = match zed_db::parse_path_list(&row.paths, row.paths_order.as_deref()) {
                    ParsedPathList::Paths(listed) => listed,
                    ParsedPathList::TooMany => {
                        ScanDiagnostics::inc(&mut diagnostics.zed_oversize);
                        ScanDiagnostics::inc(&mut diagnostics.zed_rejected);
                        continue;
                    }
                };
                if listed.is_empty() {
                    ScanDiagnostics::inc(&mut diagnostics.zed_rejected);
                    continue;
                }
                let mut paths = Vec::with_capacity(listed.len());
                let mut valid_row = true;
                for raw_path in listed {
                    match validate_local_project_path(&raw_path) {
                        Some(path) => paths.push(CandidatePath {
                            path,
                            kind: ProjectEntryKind::Directory,
                        }),
                        None => {
                            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
                            ScanDiagnostics::inc(&mut diagnostics.zed_rejected);
                            valid_row = false;
                            break;
                        }
                    }
                }
                if !valid_row || paths.is_empty() {
                    continue;
                }
                candidates.push(CandidateGroup {
                    provider,
                    paths,
                    source: provider.label.to_owned(),
                    active_rank: 1,
                    recent_order: u16::try_from(row_index).ok(),
                    multi_root: true,
                });
            }
        }
        ZedReadOutcome::Missing => ScanDiagnostics::inc(&mut diagnostics.zed_missing),
        ZedReadOutcome::Denied => ScanDiagnostics::inc(&mut diagnostics.zed_denied),
        ZedReadOutcome::Locked => ScanDiagnostics::inc(&mut diagnostics.zed_locked),
        ZedReadOutcome::Corrupt => ScanDiagnostics::inc(&mut diagnostics.zed_corrupt),
        ZedReadOutcome::Oversize => ScanDiagnostics::inc(&mut diagnostics.zed_oversize),
        ZedReadOutcome::Timeout => ScanDiagnostics::inc(&mut diagnostics.zed_timeout),
        ZedReadOutcome::Schema => ScanDiagnostics::inc(&mut diagnostics.zed_schema),
    }
    LoadedSource {
        candidates,
        diagnostics,
    }
}
