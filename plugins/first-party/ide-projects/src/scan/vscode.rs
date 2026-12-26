//! VS Code family (VS Code, Insiders, VSCodium) recent-project discovery.

use std::time::{Duration, Instant};

use crate::ProjectHost;
use crate::providers::IdeProvider;
#[cfg(test)]
use crate::providers::providers;
use crate::vscdb::{self, DbReadOutcome};

use super::diagnostics::ScanDiagnostics;
use super::paths::{file_uri_to_path, project_name, validate_local_project_path};
use super::{Project, ProjectMap, insert_project};

pub(super) const MAX_VSCODE_DB_ENTRIES: usize = 500;
pub(super) const VSCODE_DB_SCAN_BUDGET: Duration = Duration::from_millis(150);
pub(super) const VSCODE_STORAGE_ROOTS: &[&str] =
    &["~/AppData/Roaming", "~/Library/Application Support"];

pub(super) struct DbScanBudget {
    deadline: Instant,
}

impl DbScanBudget {
    pub(super) fn new(limit: Duration) -> Self {
        Self {
            deadline: Instant::now() + limit,
        }
    }

    pub(super) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(super) fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DbCandidateOutcome {
    Authoritative,
    NoKeyOrMissing,
    Unavailable,
}

#[cfg(test)]
pub(super) fn scan_vscode_with_budget(
    host: &impl ProjectHost,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
    budget: &DbScanBudget,
) {
    for provider in providers().filter(|provider| provider.is_vscode()) {
        scan_vscode_provider(host, provider, projects, diagnostics, budget);
    }
}

pub(super) fn scan_vscode_provider(
    host: &impl ProjectHost,
    provider: &'static IdeProvider,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
    budget: &DbScanBudget,
) {
    let db_authoritative =
        scan_vscode_database_history(host, provider, projects, diagnostics, budget);
    let include_legacy_history = !db_authoritative;
    for root in VSCODE_STORAGE_ROOTS {
        for directory in provider.vscode_storage_dirs {
            let path = format!("{root}/{directory}/User/globalStorage/storage.json");
            match host.read_file(&path) {
                Ok(bytes) => {
                    ScanDiagnostics::inc(&mut diagnostics.candidate_files);
                    parse_vscode_storage_contents(
                        &bytes,
                        provider,
                        include_legacy_history,
                        projects,
                        diagnostics,
                    );
                }
                Err(error) => diagnostics.record_read_error(&error),
            }
        }
    }
}

pub(super) fn vscode_shared_state_path(provider: &IdeProvider) -> Option<String> {
    let directory = match provider.id {
        "vscode" => ".vscode-shared",
        "vscode-insiders" => ".vscode-insiders-shared",
        "vscodium" => ".vscode-oss-shared",
        _ => return None,
    };
    Some(format!("~/{directory}/sharedStorage/state.vscdb"))
}

pub(super) fn vscode_global_state_paths(provider: &IdeProvider) -> Vec<String> {
    let mut paths = Vec::new();
    for root in VSCODE_STORAGE_ROOTS {
        for directory in provider.vscode_storage_dirs {
            paths.push(format!("{root}/{directory}/User/globalStorage/state.vscdb"));
        }
    }
    paths
}

#[cfg(test)]
pub(super) fn vscode_database_candidates(provider: &IdeProvider) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(shared) = vscode_shared_state_path(provider) {
        candidates.push(shared);
    }
    candidates.extend(vscode_global_state_paths(provider));
    candidates
}

pub(super) fn scan_vscode_database_history(
    host: &impl ProjectHost,
    provider: &'static IdeProvider,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
    budget: &DbScanBudget,
) -> bool {
    if !host.path_service_available() {
        return false;
    }
    if let Some(shared) = vscode_shared_state_path(provider) {
        match scan_vscode_database_candidate(host, provider, &shared, projects, diagnostics, budget)
        {
            DbCandidateOutcome::Authoritative => return true,
            DbCandidateOutcome::Unavailable => return false,
            DbCandidateOutcome::NoKeyOrMissing => {}
        }
    }
    for global in vscode_global_state_paths(provider) {
        match scan_vscode_database_candidate(host, provider, &global, projects, diagnostics, budget)
        {
            DbCandidateOutcome::Authoritative => return true,
            DbCandidateOutcome::Unavailable => return false,
            DbCandidateOutcome::NoKeyOrMissing => {}
        }
    }
    false
}

pub(super) fn scan_vscode_database_candidate(
    host: &impl ProjectHost,
    provider: &'static IdeProvider,
    candidate: &str,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
    budget: &DbScanBudget,
) -> DbCandidateOutcome {
    if budget.expired() {
        ScanDiagnostics::inc(&mut diagnostics.db_budget);
        return DbCandidateOutcome::Unavailable;
    }
    let resolved = match host.resolve_read_path(candidate) {
        Ok(path) => path,
        Err(error) => {
            let lower = error.to_ascii_lowercase();
            if lower.contains("does not exist")
                || lower.contains("not found")
                || lower.contains("inaccessible")
            {
                ScanDiagnostics::inc(&mut diagnostics.db_missing);
                return DbCandidateOutcome::NoKeyOrMissing;
            }
            ScanDiagnostics::inc(&mut diagnostics.db_denied);
            return DbCandidateOutcome::Unavailable;
        }
    };
    match vscdb::read_recent_paths_value(std::path::Path::new(&resolved), budget.deadline()) {
        DbReadOutcome::Valid(value) => {
            match parse_vscode_database_value(&value, provider, projects, diagnostics) {
                Ok(()) => {
                    ScanDiagnostics::inc(&mut diagnostics.db_ok);
                    DbCandidateOutcome::Authoritative
                }
                Err(()) => {
                    ScanDiagnostics::inc(&mut diagnostics.db_invalid);
                    DbCandidateOutcome::Unavailable
                }
            }
        }
        DbReadOutcome::MissingKey => {
            ScanDiagnostics::inc(&mut diagnostics.db_no_key);
            DbCandidateOutcome::NoKeyOrMissing
        }
        DbReadOutcome::MissingFile => {
            ScanDiagnostics::inc(&mut diagnostics.db_missing);
            DbCandidateOutcome::NoKeyOrMissing
        }
        DbReadOutcome::TooLarge => {
            ScanDiagnostics::inc(&mut diagnostics.db_oversize);
            DbCandidateOutcome::Unavailable
        }
        DbReadOutcome::InvalidValue => {
            ScanDiagnostics::inc(&mut diagnostics.db_invalid);
            DbCandidateOutcome::Unavailable
        }
        DbReadOutcome::Locked => {
            ScanDiagnostics::inc(&mut diagnostics.db_locked);
            DbCandidateOutcome::Unavailable
        }
        DbReadOutcome::TimedOut => {
            ScanDiagnostics::inc(&mut diagnostics.db_timeout);
            DbCandidateOutcome::Unavailable
        }
        DbReadOutcome::BudgetExhausted => {
            ScanDiagnostics::inc(&mut diagnostics.db_budget);
            DbCandidateOutcome::Unavailable
        }
        DbReadOutcome::Corrupt => {
            ScanDiagnostics::inc(&mut diagnostics.db_corrupt);
            DbCandidateOutcome::Unavailable
        }
    }
}

#[cfg(test)]
pub(super) fn parse_vscode_storage(
    bytes: &[u8],
    provider: &'static IdeProvider,
    projects: &mut ProjectMap,
) {
    let mut diagnostics = ScanDiagnostics::default();
    parse_vscode_storage_contents(bytes, provider, true, projects, &mut diagnostics);
}

pub(super) fn parse_vscode_storage_contents(
    bytes: &[u8],
    provider: &'static IdeProvider,
    include_legacy_history: bool,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    let parsed_before = diagnostics.parsed_paths;
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        ScanDiagnostics::inc(&mut diagnostics.unrecognized_format);
        return;
    };
    let mut recognized = false;

    if let Some(window) = value.pointer("/windowsState/lastActiveWindow")
        && !window.is_null()
    {
        recognized = true;
        collect_vscode_window(window, provider, 2, None, projects, diagnostics);
    }
    if let Some(windows) = value
        .pointer("/windowsState/openedWindows")
        .and_then(serde_json::Value::as_array)
    {
        recognized = true;
        for window in windows {
            collect_vscode_window(window, provider, 1, None, projects, diagnostics);
        }
    }
    if let Some(workspaces) = value
        .pointer("/profileAssociations/workspaces")
        .and_then(serde_json::Value::as_object)
    {
        recognized = true;
        for uri in workspaces.keys() {
            insert_vscode_uri(uri, provider, 1, None, projects, diagnostics);
        }
    }
    if let Some(backups) = value.pointer("/backupWorkspaces") {
        recognized = true;
        if backups.is_array() {
            collect_vscode_collection(backups, provider, false, projects, diagnostics);
        } else {
            if let Some(workspaces) = backups.get("workspaces") {
                collect_vscode_collection(workspaces, provider, false, projects, diagnostics);
            }
            if let Some(folders) = backups.get("folders") {
                collect_vscode_collection(folders, provider, false, projects, diagnostics);
            }
        }
    }
    if let Some(entries) = value
        .pointer("/openedPathsList/entries")
        .and_then(serde_json::Value::as_array)
    {
        recognized = true;
        if include_legacy_history {
            for (index, entry) in entries.iter().enumerate() {
                collect_vscode_window(
                    entry,
                    provider,
                    1,
                    Some(index as u16),
                    projects,
                    diagnostics,
                );
            }
        }
    }
    if let Some(legacy_workspaces) = value.pointer("/openedPathsList/workspaces3") {
        recognized = true;
        if include_legacy_history {
            collect_vscode_collection(legacy_workspaces, provider, true, projects, diagnostics);
        }
    }
    if !recognized {
        ScanDiagnostics::inc(&mut diagnostics.unrecognized_format);
    } else if diagnostics.parsed_paths == parsed_before {
        ScanDiagnostics::inc(&mut diagnostics.parsed_zero);
    }
}

pub(super) fn parse_vscode_database_value(
    value: &str,
    provider: &'static IdeProvider,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) -> Result<(), ()> {
    let value: serde_json::Value = serde_json::from_str(value).map_err(|_| ())?;
    let entries = value
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or(())?;
    if entries.len() > MAX_VSCODE_DB_ENTRIES {
        return Err(());
    }
    for (index, entry) in entries.iter().enumerate() {
        collect_vscode_database_entry(entry, provider, index as u16, projects, diagnostics);
    }
    Ok(())
}

pub(super) fn collect_vscode_database_entry(
    entry: &serde_json::Value,
    provider: &'static IdeProvider,
    recent_order: u16,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    let Some(entry) = entry.as_object() else {
        ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
        return;
    };
    match entry.get("remoteAuthority") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(authority)) if authority.trim().is_empty() => {}
        Some(_) => {
            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
            return;
        }
    }
    if let Some(folder) = entry.get("folderUri") {
        let Some(uri) = folder.as_str() else {
            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
            return;
        };
        insert_vscode_database_uri(uri, provider, recent_order, false, projects, diagnostics);
    }
    if let Some(workspace) = entry.get("workspace") {
        match workspace.as_object() {
            Some(workspace) => {
                if let Some(config_path) = workspace.get("configPath") {
                    let Some(uri) = config_path.as_str() else {
                        ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
                        return;
                    };
                    insert_vscode_database_uri(
                        uri,
                        provider,
                        recent_order,
                        true,
                        projects,
                        diagnostics,
                    );
                }
            }
            None if workspace.is_null() => {}
            None => ScanDiagnostics::inc(&mut diagnostics.rejected_paths),
        }
    }
}

pub(super) fn insert_vscode_database_uri(
    uri: &str,
    provider: &'static IdeProvider,
    recent_order: u16,
    require_workspace_suffix: bool,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    let Some(path) = file_uri_to_path(uri).and_then(|path| validate_local_project_path(&path))
    else {
        ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
        return;
    };
    if require_workspace_suffix && !path.to_ascii_lowercase().ends_with(".code-workspace") {
        ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
        return;
    }
    ScanDiagnostics::inc(&mut diagnostics.parsed_paths);
    insert_project(
        projects,
        Project {
            provider,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: provider.label.to_owned(),
            active_rank: 1,
            recent_order: Some(recent_order),
        },
    );
}

pub(super) fn collect_vscode_collection(
    value: &serde_json::Value,
    provider: &'static IdeProvider,
    history_ordered: bool,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    match value {
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect_vscode_window(
                    item,
                    provider,
                    1,
                    history_ordered.then_some(index as u16),
                    projects,
                    diagnostics,
                );
            }
        }
        serde_json::Value::Object(items) => {
            for (key, item) in items {
                insert_vscode_uri(key, provider, 1, None, projects, diagnostics);
                collect_vscode_window(item, provider, 1, None, projects, diagnostics);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_vscode_window(
    window: &serde_json::Value,
    provider: &'static IdeProvider,
    active_rank: u8,
    recent_order: Option<u16>,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    if let Some(uri) = window.as_str() {
        insert_vscode_uri(
            uri,
            provider,
            active_rank,
            recent_order,
            projects,
            diagnostics,
        );
        return;
    }
    if let Some(folder) = window.get("folder").and_then(serde_json::Value::as_str) {
        insert_vscode_uri(
            folder,
            provider,
            active_rank,
            recent_order,
            projects,
            diagnostics,
        );
    }
    if let Some(folder_uri) = window.get("folderUri").and_then(serde_json::Value::as_str) {
        insert_vscode_uri(
            folder_uri,
            provider,
            active_rank,
            recent_order,
            projects,
            diagnostics,
        );
    }
    if let Some(config_path) = window
        .pointer("/workspaceIdentifier/configPath")
        .and_then(serde_json::Value::as_str)
    {
        insert_vscode_uri(
            config_path,
            provider,
            active_rank,
            recent_order,
            projects,
            diagnostics,
        );
    }
    if let Some(workspace) = window.get("workspace") {
        if let Some(config_path) = workspace.as_str() {
            insert_vscode_uri(
                config_path,
                provider,
                active_rank,
                recent_order,
                projects,
                diagnostics,
            );
        } else if let Some(config_path) = workspace
            .get("configPath")
            .and_then(serde_json::Value::as_str)
        {
            insert_vscode_uri(
                config_path,
                provider,
                active_rank,
                recent_order,
                projects,
                diagnostics,
            );
        }
    }
    if let Some(config_path) = window.get("configPath").and_then(serde_json::Value::as_str) {
        insert_vscode_uri(
            config_path,
            provider,
            active_rank,
            recent_order,
            projects,
            diagnostics,
        );
    }
}

pub(super) fn insert_vscode_uri(
    uri: &str,
    provider: &'static IdeProvider,
    active_rank: u8,
    recent_order: Option<u16>,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) {
    let Some(path) = file_uri_to_path(uri).and_then(|path| validate_local_project_path(&path))
    else {
        ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
        return;
    };
    ScanDiagnostics::inc(&mut diagnostics.parsed_paths);
    insert_project(
        projects,
        Project {
            provider,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: provider.label.to_owned(),
            active_rank,
            recent_order,
        },
    );
}
