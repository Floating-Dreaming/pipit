//! On-demand project discovery from IDE-owned recent-project state.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::providers::{
    IdeProvider, JetBrainsConfigPrefix, compare_jetbrains_versions, jetbrains_config_match,
    providers,
};
use crate::sublime_session::{self, ParsedArray, SUBLIME_MAX_ENTRIES};
use crate::vscdb::{self, DbReadOutcome};
use crate::zed_db::{self, ParsedPathList, ZedReadOutcome};
use crate::{EntryMetadata, ProjectHost};

pub(crate) const MAX_PROJECTS: usize = 400;
pub(crate) const MAX_CANDIDATE_CHECKS: usize = 500;
pub(crate) const SCAN_TTL: Duration = Duration::from_secs(5);
const MAX_PATH_BYTES: usize = 1024;
const MAX_JETBRAINS_XML_FILES: usize = 32;
const MAX_JETBRAINS_XML_TOTAL_BYTES: usize = 2 * 1024 * 1024;
const MAX_VSCODE_DB_ENTRIES: usize = 500;
const VSCODE_DB_SCAN_BUDGET: Duration = Duration::from_millis(150);

const ZED_WINDOWS_DATABASE: &str = "~/AppData/Local/Zed/db/0-stable/db.sqlite";
const ZED_MACOS_DATABASE: &str = "~/Library/Application Support/Zed/db/0-stable/db.sqlite";

const SUBLIME_WINDOWS_ST4: &str = "~/AppData/Roaming/Sublime Text";
const SUBLIME_WINDOWS_ST3: &str = "~/AppData/Roaming/Sublime Text 3";
const SUBLIME_MACOS_ST4: &str = "~/Library/Application Support/Sublime Text";
const SUBLIME_MACOS_ST3: &str = "~/Library/Application Support/Sublime Text 3";
const SUBLIME_SESSION_RELATIVE: &str = "Local/Session.sublime_session";
const SUBLIME_HEAD_BYTES: u64 = 64 * 1024;
const SUBLIME_TAIL_BYTES: u64 = 1024 * 1024;
const SUBLIME_READ_CHUNK: u32 = 256 * 1024;

const VSCODE_STORAGE_ROOTS: &[&str] = &["~/AppData/Roaming", "~/Library/Application Support"];

const JETBRAINS_ROOTS: &[&str] = &[
    "~/AppData/Roaming/JetBrains",
    "~/Library/Application Support/JetBrains",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectEntryKind {
    Directory,
    VsCodeWorkspace,
    SublimeProject,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Project {
    pub provider: &'static IdeProvider,
    pub name: String,
    pub path: String,
    pub source: String,
    pub active_rank: u8,
    pub recent_order: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CandidatePath {
    pub path: String,
    pub kind: ProjectEntryKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CandidateGroup {
    pub provider: &'static IdeProvider,
    pub paths: Vec<CandidatePath>,
    pub source: String,
    pub active_rank: u8,
    pub recent_order: Option<u16>,
    pub multi_root: bool,
}

impl CandidateGroup {
    fn single(
        provider: &'static IdeProvider,
        path: String,
        kind: ProjectEntryKind,
        source: String,
        active_rank: u8,
        recent_order: Option<u16>,
    ) -> Self {
        Self {
            provider,
            paths: vec![CandidatePath { path, kind }],
            source,
            active_rank,
            recent_order,
            multi_root: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanDiagnostics {
    pub candidate_files: usize,
    pub candidates_missing: usize,
    pub permission_denied: usize,
    pub read_errors: usize,
    pub unrecognized_format: usize,
    pub parsed_zero: usize,
    pub parsed_paths: usize,
    pub rejected_paths: usize,
    pub projects: usize,
    pub db_missing: usize,
    pub db_denied: usize,
    pub db_no_key: usize,
    pub db_ok: usize,
    pub db_locked: usize,
    pub db_timeout: usize,
    pub db_corrupt: usize,
    pub db_oversize: usize,
    pub db_invalid: usize,
    pub db_budget: usize,
    pub metadata_checks: usize,
    pub metadata_missing: usize,
    pub metadata_denied: usize,
    pub metadata_other: usize,
    pub metadata_kind: usize,
    pub metadata_limited: usize,
    pub zed_ok: usize,
    pub zed_missing: usize,
    pub zed_denied: usize,
    pub zed_locked: usize,
    pub zed_corrupt: usize,
    pub zed_oversize: usize,
    pub zed_timeout: usize,
    pub zed_schema: usize,
    pub zed_rejected: usize,
    pub sublime_ok: usize,
    pub sublime_missing: usize,
    pub sublime_denied: usize,
    pub sublime_corrupt: usize,
    pub sublime_truncated: usize,
    pub sublime_unsupported: usize,
    pub sublime_read_errors: usize,
    pub sublime_rejected: usize,
}

impl ScanDiagnostics {
    fn inc(field: &mut usize) {
        *field = field.saturating_add(1);
    }

    fn record_read_error(&mut self, error: &str) {
        match classify_host_error(error) {
            HostErrorKind::Denied => Self::inc(&mut self.permission_denied),
            HostErrorKind::Missing => Self::inc(&mut self.candidates_missing),
            HostErrorKind::Other => Self::inc(&mut self.read_errors),
        }
    }

    fn merge(&mut self, other: &ScanDiagnostics) {
        macro_rules! merge_fields {
            ($($field:ident),* $(,)?) => {
                $(self.$field = self.$field.saturating_add(other.$field);)*
            };
        }
        merge_fields!(
            candidate_files,
            candidates_missing,
            permission_denied,
            read_errors,
            unrecognized_format,
            parsed_zero,
            parsed_paths,
            rejected_paths,
            projects,
            db_missing,
            db_denied,
            db_no_key,
            db_ok,
            db_locked,
            db_timeout,
            db_corrupt,
            db_oversize,
            db_invalid,
            db_budget,
            metadata_checks,
            metadata_missing,
            metadata_denied,
            metadata_other,
            metadata_kind,
            metadata_limited,
            zed_ok,
            zed_missing,
            zed_denied,
            zed_locked,
            zed_corrupt,
            zed_oversize,
            zed_timeout,
            zed_schema,
            zed_rejected,
            sublime_ok,
            sublime_missing,
            sublime_denied,
            sublime_corrupt,
            sublime_truncated,
            sublime_unsupported,
            sublime_read_errors,
            sublime_rejected,
        );
    }

    pub(crate) fn summary(&self) -> String {
        format!(
            "candidate_files={} candidates_missing={} permission_denied={} read_errors={} \
             unrecognized_format={} parsed_zero={} parsed_paths={} rejected_paths={} projects={} \
             db_missing={} db_denied={} db_no_key={} db_ok={} db_locked={} db_timeout={} \
             db_corrupt={} db_oversize={} db_invalid={} db_budget={} \
             metadata_checks={} metadata_missing={} metadata_denied={} metadata_other={} \
             metadata_kind={} metadata_limited={} \
             zed_ok={} zed_missing={} zed_denied={} zed_locked={} zed_corrupt={} zed_oversize={} \
             zed_timeout={} zed_schema={} zed_rejected={} \
             sublime_ok={} sublime_missing={} sublime_denied={} sublime_corrupt={} \
             sublime_truncated={} sublime_unsupported={} sublime_read_errors={} \
             sublime_rejected={}",
            self.candidate_files,
            self.candidates_missing,
            self.permission_denied,
            self.read_errors,
            self.unrecognized_format,
            self.parsed_zero,
            self.parsed_paths,
            self.rejected_paths,
            self.projects,
            self.db_missing,
            self.db_denied,
            self.db_no_key,
            self.db_ok,
            self.db_locked,
            self.db_timeout,
            self.db_corrupt,
            self.db_oversize,
            self.db_invalid,
            self.db_budget,
            self.metadata_checks,
            self.metadata_missing,
            self.metadata_denied,
            self.metadata_other,
            self.metadata_kind,
            self.metadata_limited,
            self.zed_ok,
            self.zed_missing,
            self.zed_denied,
            self.zed_locked,
            self.zed_corrupt,
            self.zed_oversize,
            self.zed_timeout,
            self.zed_schema,
            self.zed_rejected,
            self.sublime_ok,
            self.sublime_missing,
            self.sublime_denied,
            self.sublime_corrupt,
            self.sublime_truncated,
            self.sublime_unsupported,
            self.sublime_read_errors,
            self.sublime_rejected
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostErrorKind {
    Missing,
    Denied,
    Other,
}

fn classify_host_error(error: &str) -> HostErrorKind {
    let lower = error.to_ascii_lowercase();
    if lower.contains("filesystem_read")
        || lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("not allowed")
    {
        HostErrorKind::Denied
    } else if lower.contains("does not exist")
        || lower.contains("not found")
        || lower.contains("missing")
        || lower.contains("not a file")
        || lower.contains("not a directory")
        || lower.contains("inaccessible")
    {
        HostErrorKind::Missing
    } else {
        HostErrorKind::Other
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QueryDiagnostics {
    pub scanned_projects: usize,
    pub selected_projects: usize,
    pub filtered_out: usize,
}

impl QueryDiagnostics {
    pub(crate) fn summary(&self) -> String {
        format!(
            "query_scanned_projects={} query_selected_projects={} query_filtered_out={}",
            self.scanned_projects, self.selected_projects, self.filtered_out
        )
    }
}

pub(crate) type ProjectMap = std::collections::BTreeMap<(&'static str, String), Project>;

pub(crate) fn selected_source_ids(scope_id: &str) -> Vec<&'static str> {
    providers()
        .filter(|provider| provider.scope_matches(scope_id))
        .map(|provider| provider.id)
        .collect()
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedSource {
    pub candidates: Vec<CandidateGroup>,
    pub diagnostics: ScanDiagnostics,
}

#[derive(Clone, Debug)]
struct CachedSource {
    candidates: Vec<CandidateGroup>,
    diagnostics: ScanDiagnostics,
    loaded_at: Instant,
}

#[derive(Clone, Debug)]
struct MaterializedScope {
    source_ids: Vec<&'static str>,
    projects: Vec<Project>,
    diagnostics: ScanDiagnostics,
}

#[derive(Default)]
pub(crate) struct ScopeCache {
    sources: BTreeMap<&'static str, CachedSource>,
    materialized: Option<MaterializedScope>,
}

impl ScopeCache {
    pub(crate) fn projects_for_scope(
        &mut self,
        host: &impl ProjectHost,
        scope_id: &str,
        now: Instant,
    ) -> &[Project] {
        let selected = selected_source_ids(scope_id);
        let stale: Vec<&'static str> = selected
            .iter()
            .copied()
            .filter(|id| {
                self.sources.get(id).is_none_or(|source| {
                    now.saturating_duration_since(source.loaded_at) >= SCAN_TTL
                })
            })
            .collect();
        if !stale.is_empty() {
            let home = host.home();
            let loaded = load_sources(host, home.as_deref(), &stale);
            for id in &stale {
                let source = loaded.get(id).cloned().unwrap_or(LoadedSource {
                    candidates: Vec::new(),
                    diagnostics: ScanDiagnostics::default(),
                });
                self.sources.insert(
                    id,
                    CachedSource {
                        candidates: source.candidates,
                        diagnostics: source.diagnostics,
                        loaded_at: now,
                    },
                );
            }
        }
        let needs_materialize = match &self.materialized {
            Some(materialized) => materialized.source_ids != selected || !stale.is_empty(),
            None => true,
        };
        if needs_materialize {
            let loaded: BTreeMap<&'static str, LoadedSource> = selected
                .iter()
                .filter_map(|id| {
                    self.sources.get(id).map(|source| {
                        (
                            *id,
                            LoadedSource {
                                candidates: source.candidates.clone(),
                                diagnostics: source.diagnostics,
                            },
                        )
                    })
                })
                .collect();
            let (projects, diagnostics) = materialize_candidates(host, &selected, &loaded);
            self.materialized = Some(MaterializedScope {
                source_ids: selected,
                projects,
                diagnostics,
            });
        }
        &self.materialized.as_ref().expect("materialized").projects
    }

    pub(crate) fn diagnostics(&self) -> ScanDiagnostics {
        self.materialized
            .as_ref()
            .map(|materialized| materialized.diagnostics)
            .unwrap_or_default()
    }
}

pub(crate) fn load_sources(
    host: &impl ProjectHost,
    home: Option<&str>,
    ids: &[&'static str],
) -> BTreeMap<&'static str, LoadedSource> {
    let mut loaded = BTreeMap::new();

    let vscode_ids: Vec<&'static str> = providers()
        .filter(|provider| provider.is_vscode() && ids.contains(&provider.id))
        .map(|provider| provider.id)
        .collect();
    if !vscode_ids.is_empty() {
        let budget = DbScanBudget::new(VSCODE_DB_SCAN_BUDGET);
        for provider in
            providers().filter(|provider| provider.is_vscode() && ids.contains(&provider.id))
        {
            let mut projects = ProjectMap::new();
            let mut diagnostics = ScanDiagnostics::default();
            scan_vscode_provider(host, provider, &mut projects, &mut diagnostics, &budget);
            loaded.insert(
                provider.id,
                LoadedSource {
                    candidates: projects_to_candidates(projects),
                    diagnostics,
                },
            );
        }
    }

    let jetbrains_ids: Vec<&'static str> = providers()
        .filter(|provider| provider.is_jetbrains() && ids.contains(&provider.id))
        .map(|provider| provider.id)
        .collect();
    if !jetbrains_ids.is_empty() {
        load_jetbrains_sources(host, home, &jetbrains_ids, &mut loaded);
    }

    if ids.contains(&"zed") {
        loaded.insert("zed", load_zed_source(host));
    }
    if ids.contains(&"sublime") {
        loaded.insert("sublime", load_sublime_source(host));
    }

    for id in ids {
        loaded.entry(*id).or_insert_with(|| LoadedSource {
            candidates: Vec::new(),
            diagnostics: ScanDiagnostics::default(),
        });
    }
    loaded
}

fn projects_to_candidates(projects: ProjectMap) -> Vec<CandidateGroup> {
    projects
        .into_values()
        .map(|project| {
            let kind = project_entry_kind(project.provider, &project.path);
            CandidateGroup::single(
                project.provider,
                project.path,
                kind,
                project.source,
                project.active_rank,
                project.recent_order,
            )
        })
        .collect()
}

fn group_order(left: &CandidateGroup, right: &CandidateGroup) -> Ordering {
    let left_path = left
        .paths
        .first()
        .map(|path| path.path.as_str())
        .unwrap_or("");
    let right_path = right
        .paths
        .first()
        .map(|path| path.path.as_str())
        .unwrap_or("");
    let left_name = project_name(left_path).unwrap_or_else(|| left_path.to_owned());
    let right_name = project_name(right_path).unwrap_or_else(|| right_path.to_owned());
    right
        .active_rank
        .cmp(&left.active_rank)
        .then_with(|| {
            recent_order_key_value(left.recent_order)
                .cmp(&recent_order_key_value(right.recent_order))
        })
        .then_with(|| left_name.cmp(&right_name))
        .then_with(|| left_path.cmp(right_path))
        .then_with(|| left.provider.id.cmp(right.provider.id))
}

fn recent_order_key_value(value: Option<u16>) -> u16 {
    value.unwrap_or(u16::MAX)
}

fn materialize_candidates(
    host: &impl ProjectHost,
    ids: &[&'static str],
    loaded: &BTreeMap<&'static str, LoadedSource>,
) -> (Vec<Project>, ScanDiagnostics) {
    let mut diagnostics = ScanDiagnostics::default();
    let mut groups: Vec<&CandidateGroup> = Vec::new();
    for id in ids {
        if let Some(source) = loaded.get(id) {
            diagnostics.merge(&source.diagnostics);
            groups.extend(source.candidates.iter());
        }
    }
    groups.sort_by(|left, right| group_order(left, right));

    let mut accepted = ProjectMap::new();
    let mut probed: BTreeMap<String, EntryMetadata> = BTreeMap::new();
    let mut checks = 0usize;
    'groups: for group in groups {
        if accepted.len() >= MAX_PROJECTS {
            break;
        }
        if group.paths.is_empty() {
            continue;
        }
        let mut metadata = Vec::with_capacity(group.paths.len());
        for candidate in &group.paths {
            let key = project_identity_path(&candidate.path);
            let meta = match probed.get(&key) {
                Some(meta) => *meta,
                None => {
                    if checks >= MAX_CANDIDATE_CHECKS {
                        ScanDiagnostics::inc(&mut diagnostics.metadata_limited);
                        break 'groups;
                    }
                    let meta = host.metadata(&candidate.path);
                    checks += 1;
                    ScanDiagnostics::inc(&mut diagnostics.metadata_checks);
                    match meta {
                        EntryMetadata::Missing => {
                            ScanDiagnostics::inc(&mut diagnostics.metadata_missing)
                        }
                        EntryMetadata::Denied => {
                            ScanDiagnostics::inc(&mut diagnostics.metadata_denied)
                        }
                        EntryMetadata::Other => {
                            ScanDiagnostics::inc(&mut diagnostics.metadata_other)
                        }
                        EntryMetadata::Directory | EntryMetadata::File { .. } => {}
                    }
                    probed.insert(key, meta);
                    meta
                }
            };
            metadata.push(meta);
        }

        if group.multi_root {
            let all_exist = metadata.iter().all(|meta| meta.exists());
            if !all_exist {
                continue;
            }
            let has_directory = metadata
                .iter()
                .any(|meta| matches!(meta, EntryMetadata::Directory));
            if !has_directory {
                continue;
            }
            for (candidate, meta) in group.paths.iter().zip(metadata.iter()) {
                if !matches!(meta, EntryMetadata::Directory)
                    || candidate.kind != ProjectEntryKind::Directory
                {
                    continue;
                }
                insert_accepted(&mut accepted, group, candidate);
            }
        } else {
            let candidate = &group.paths[0];
            let meta = metadata[0];
            let matches_kind = match candidate.kind {
                ProjectEntryKind::Directory => matches!(meta, EntryMetadata::Directory),
                ProjectEntryKind::VsCodeWorkspace | ProjectEntryKind::SublimeProject => {
                    matches!(meta, EntryMetadata::File { .. })
                }
            };
            if !matches_kind {
                if meta.exists() {
                    ScanDiagnostics::inc(&mut diagnostics.metadata_kind);
                }
                continue;
            }
            insert_accepted(&mut accepted, group, candidate);
        }
    }

    let mut projects: Vec<_> = accepted.into_values().collect();
    projects.sort_by(project_order);
    projects.truncate(MAX_PROJECTS);
    diagnostics.projects = projects.len();
    (projects, diagnostics)
}

fn insert_accepted(accepted: &mut ProjectMap, group: &CandidateGroup, candidate: &CandidatePath) {
    insert_project(
        accepted,
        Project {
            provider: group.provider,
            name: project_name(&candidate.path).unwrap_or_else(|| candidate.path.clone()),
            path: candidate.path.clone(),
            source: group.source.clone(),
            active_rank: group.active_rank,
            recent_order: group.recent_order,
        },
    );
}

pub(crate) fn project_entry_kind(provider: &IdeProvider, path: &str) -> ProjectEntryKind {
    let lower = path.to_ascii_lowercase();
    match provider.family {
        crate::providers::IdeFamily::VSCode if lower.ends_with(".code-workspace") => {
            ProjectEntryKind::VsCodeWorkspace
        }
        crate::providers::IdeFamily::Sublime if lower.ends_with(".sublime-project") => {
            ProjectEntryKind::SublimeProject
        }
        _ => ProjectEntryKind::Directory,
    }
}

pub(crate) fn stat_metadata(path: &Path) -> EntryMetadata {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => EntryMetadata::Directory,
        Ok(metadata) if metadata.is_file() => EntryMetadata::File {
            len: metadata.len(),
        },
        Ok(_) => EntryMetadata::Other,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => EntryMetadata::Missing,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => EntryMetadata::Denied,
        Err(_) => EntryMetadata::Other,
    }
}

#[cfg(test)]
pub(crate) fn scan_projects_with_home_and_diagnostics(
    host: &impl ProjectHost,
    home: Option<&str>,
) -> (Vec<Project>, ScanDiagnostics) {
    let ids = selected_source_ids("ide-projects");
    let loaded = load_sources(host, home, &ids);
    materialize_candidates(host, &ids, &loaded)
}

#[cfg(test)]
pub(crate) fn scan_projects_with_home(host: &impl ProjectHost, home: Option<&str>) -> Vec<Project> {
    scan_projects_with_home_and_diagnostics(host, home).0
}

struct DbScanBudget {
    deadline: Instant,
}

impl DbScanBudget {
    fn new(limit: Duration) -> Self {
        Self {
            deadline: Instant::now() + limit,
        }
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DbCandidateOutcome {
    Authoritative,
    NoKeyOrMissing,
    Unavailable,
}

#[cfg(test)]
fn scan_vscode_with_budget(
    host: &impl ProjectHost,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
    budget: &DbScanBudget,
) {
    for provider in providers().filter(|provider| provider.is_vscode()) {
        scan_vscode_provider(host, provider, projects, diagnostics, budget);
    }
}

fn scan_vscode_provider(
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

fn vscode_shared_state_path(provider: &IdeProvider) -> Option<String> {
    let directory = match provider.id {
        "vscode" => ".vscode-shared",
        "vscode-insiders" => ".vscode-insiders-shared",
        "vscodium" => ".vscode-oss-shared",
        _ => return None,
    };
    Some(format!("~/{directory}/sharedStorage/state.vscdb"))
}

fn vscode_global_state_paths(provider: &IdeProvider) -> Vec<String> {
    let mut paths = Vec::new();
    for root in VSCODE_STORAGE_ROOTS {
        for directory in provider.vscode_storage_dirs {
            paths.push(format!("{root}/{directory}/User/globalStorage/state.vscdb"));
        }
    }
    paths
}

#[cfg(test)]
fn vscode_database_candidates(provider: &IdeProvider) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(shared) = vscode_shared_state_path(provider) {
        candidates.push(shared);
    }
    candidates.extend(vscode_global_state_paths(provider));
    candidates
}

fn scan_vscode_database_history(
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

fn scan_vscode_database_candidate(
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

fn collect_jetbrains_candidates(
    host: &impl ProjectHost,
    diagnostics: &mut ScanDiagnostics,
) -> Vec<JetBrainsCandidate> {
    let mut candidates = Vec::new();
    for root in JETBRAINS_ROOTS {
        let entries = match host.list_files(root) {
            Ok(entries) => entries,
            Err(error) => {
                diagnostics.record_read_error(&error);
                continue;
            }
        };
        for entry in entries {
            if entry.is_directory {
                continue;
            }
            let Some(file_rank) = jetbrains_file_rank(&entry.path) else {
                continue;
            };
            let Some((provider, prefix, version)) = jetbrains_config_for_path(&entry.path) else {
                continue;
            };
            candidates.push(JetBrainsCandidate {
                path: entry.path.clone(),
                provider,
                config_prefix: prefix.prefix,
                source: format!("{} {version}", prefix.source_label),
                version: version.to_owned(),
                file_rank,
            });
        }
    }
    candidates
}

fn load_jetbrains_sources(
    host: &impl ProjectHost,
    home: Option<&str>,
    provider_ids: &[&'static str],
    loaded: &mut BTreeMap<&'static str, LoadedSource>,
) {
    let mut listing_diagnostics = ScanDiagnostics::default();
    let candidates = collect_jetbrains_candidates(host, &mut listing_diagnostics);
    let mut projects_by_provider: BTreeMap<&'static str, ProjectMap> = provider_ids
        .iter()
        .map(|id| (*id, ProjectMap::new()))
        .collect();
    let mut diagnostics_by_provider: BTreeMap<&'static str, ScanDiagnostics> = provider_ids
        .iter()
        .map(|id| (*id, ScanDiagnostics::default()))
        .collect();
    if let Some(first) = provider_ids.first()
        && let Some(diagnostics) = diagnostics_by_provider.get_mut(first)
    {
        diagnostics.merge(&listing_diagnostics);
    }

    let mut accepted_versions: Vec<AcceptedJetBrainsVersion> = Vec::new();
    let mut bytes_budget = MAX_JETBRAINS_XML_TOTAL_BYTES;
    for candidate in plan_jetbrains_scans_for(candidates, provider_ids) {
        if bytes_budget == 0 {
            break;
        }
        if let Some(accepted) = accepted_versions
            .iter()
            .find(|accepted| accepted.matches(&candidate))
            && compare_jetbrains_versions(&candidate.version, &accepted.version) == Ordering::Less
        {
            continue;
        }
        let (Some(diagnostics), Some(projects)) = (
            diagnostics_by_provider.get_mut(candidate.provider.id),
            projects_by_provider.get_mut(candidate.provider.id),
        ) else {
            continue;
        };
        let bytes = match host.read_file(&candidate.path) {
            Ok(bytes) => {
                ScanDiagnostics::inc(&mut diagnostics.candidate_files);
                bytes
            }
            Err(error) => {
                diagnostics.record_read_error(&error);
                continue;
            }
        };
        if bytes.len() > bytes_budget {
            continue;
        }
        bytes_budget -= bytes.len();
        if !parse_jetbrains_xml_with_diagnostics(
            &bytes,
            home,
            candidate.provider,
            &candidate.source,
            projects,
            diagnostics,
        ) {
            continue;
        }
        match accepted_versions
            .iter_mut()
            .find(|accepted| accepted.matches(&candidate))
        {
            Some(accepted) => {
                if compare_jetbrains_versions(&candidate.version, &accepted.version)
                    == Ordering::Greater
                {
                    accepted.version = candidate.version;
                }
            }
            None => accepted_versions.push(AcceptedJetBrainsVersion {
                provider_id: candidate.provider.id,
                config_prefix: candidate.config_prefix,
                version: candidate.version,
            }),
        }
    }

    for id in provider_ids {
        let projects = projects_by_provider.remove(id).unwrap_or_default();
        let diagnostics = diagnostics_by_provider.remove(id).unwrap_or_default();
        loaded.insert(
            *id,
            LoadedSource {
                candidates: projects_to_candidates(projects),
                diagnostics,
            },
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct JetBrainsCandidate {
    path: String,
    provider: &'static IdeProvider,
    config_prefix: &'static str,
    source: String,
    version: String,
    file_rank: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AcceptedJetBrainsVersion {
    provider_id: &'static str,
    config_prefix: &'static str,
    version: String,
}

impl AcceptedJetBrainsVersion {
    fn matches(&self, candidate: &JetBrainsCandidate) -> bool {
        self.provider_id == candidate.provider.id && self.config_prefix == candidate.config_prefix
    }
}

/// Orders the bounded read plan.
///
/// Candidates are grouped per JetBrains provider and read round-robin so every
/// provider with candidates gets its first (newest) configuration file before
/// any provider receives an additional slot. Within a provider, newer numeric
/// versions come first and `recentProjects.xml` precedes
/// `recentProjectDirectories.xml` in the same configuration directory.
#[cfg(test)]
fn plan_jetbrains_scans(candidates: Vec<JetBrainsCandidate>) -> Vec<JetBrainsCandidate> {
    let all_ids: Vec<&'static str> = providers()
        .filter(|provider| provider.is_jetbrains())
        .map(|provider| provider.id)
        .collect();
    plan_jetbrains_scans_for(candidates, &all_ids)
}

fn plan_jetbrains_scans_for(
    candidates: Vec<JetBrainsCandidate>,
    provider_ids: &[&'static str],
) -> Vec<JetBrainsCandidate> {
    let jetbrains_providers: Vec<_> = providers()
        .filter(|provider| provider.is_jetbrains() && provider_ids.contains(&provider.id))
        .collect();
    let mut groups: Vec<Vec<JetBrainsCandidate>> =
        jetbrains_providers.iter().map(|_| Vec::new()).collect();
    for candidate in candidates {
        let Some(index) = jetbrains_providers
            .iter()
            .position(|provider| provider.id == candidate.provider.id)
        else {
            continue;
        };
        groups[index].push(candidate);
    }
    for group in &mut groups {
        group.sort_by(jetbrains_candidate_order);
        group.dedup_by(|left, right| left.path == right.path);
    }

    let mut plan = Vec::new();
    let mut next_indices = vec![0usize; groups.len()];
    loop {
        let mut progressed = false;
        for (group, next_index) in groups.iter().zip(next_indices.iter_mut()) {
            if plan.len() >= MAX_JETBRAINS_XML_FILES {
                return plan;
            }
            let Some(candidate) = group.get(*next_index) else {
                continue;
            };
            *next_index += 1;
            plan.push(candidate.clone());
            progressed = true;
        }
        if !progressed {
            return plan;
        }
    }
}

fn jetbrains_candidate_order(left: &JetBrainsCandidate, right: &JetBrainsCandidate) -> Ordering {
    compare_jetbrains_versions(&right.version, &left.version)
        .then_with(|| left.file_rank.cmp(&right.file_rank))
        .then_with(|| left.path.cmp(&right.path))
}

fn jetbrains_file_rank(path: &str) -> Option<u8> {
    let file_name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match file_name.as_str() {
        "recentprojects.xml" => Some(0),
        "recentprojectdirectories.xml" => Some(1),
        _ => None,
    }
}

fn jetbrains_config_for_path(
    path: &str,
) -> Option<(&'static IdeProvider, JetBrainsConfigPrefix, &str)> {
    let parts: Vec<_> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    for (index, part) in parts.iter().enumerate() {
        if *part != "JetBrains" {
            continue;
        }
        let Some(product) = parts.get(index + 1) else {
            continue;
        };
        if parts.get(index + 2).copied() != Some("options") {
            continue;
        }
        if let Some(matched) = jetbrains_config_match(product) {
            return Some(matched);
        }
    }
    None
}

fn zed_database_path_for_platform(windows: bool) -> &'static str {
    if windows {
        ZED_WINDOWS_DATABASE
    } else {
        ZED_MACOS_DATABASE
    }
}

fn load_zed_source(host: &impl ProjectHost) -> LoadedSource {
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

struct SessionWindows {
    head: Vec<u8>,
    tail: Vec<u8>,
}

fn read_file_range_bounded(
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

fn read_sublime_windows(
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

fn select_sublime_session(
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

fn sublime_platform_directories(windows: bool) -> (&'static str, &'static str, bool) {
    if windows {
        (SUBLIME_WINDOWS_ST4, SUBLIME_WINDOWS_ST3, true)
    } else {
        (SUBLIME_MACOS_ST4, SUBLIME_MACOS_ST3, false)
    }
}

fn load_sublime_source(host: &impl ProjectHost) -> LoadedSource {
    let (st4, st3, windows_style) = sublime_platform_directories(cfg!(windows));
    load_sublime_pair(host, st4, st3, windows_style)
}

fn load_sublime_pair(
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

#[cfg(test)]
fn parse_vscode_storage(bytes: &[u8], provider: &'static IdeProvider, projects: &mut ProjectMap) {
    let mut diagnostics = ScanDiagnostics::default();
    parse_vscode_storage_contents(bytes, provider, true, projects, &mut diagnostics);
}

fn parse_vscode_storage_contents(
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

fn parse_vscode_database_value(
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

fn collect_vscode_database_entry(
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

fn insert_vscode_database_uri(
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

fn collect_vscode_collection(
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

fn collect_vscode_window(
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

fn insert_vscode_uri(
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

#[cfg(test)]
fn parse_jetbrains_xml(
    bytes: &[u8],
    home: Option<&str>,
    provider: &'static IdeProvider,
    source: &str,
    projects: &mut ProjectMap,
) -> bool {
    let mut diagnostics = ScanDiagnostics::default();
    parse_jetbrains_xml_with_diagnostics(bytes, home, provider, source, projects, &mut diagnostics)
}

fn parse_jetbrains_xml_with_diagnostics(
    bytes: &[u8],
    home: Option<&str>,
    provider: &'static IdeProvider,
    source: &str,
    projects: &mut ProjectMap,
    diagnostics: &mut ScanDiagnostics,
) -> bool {
    let parsed_before = diagnostics.parsed_paths;
    let Ok(xml) = std::str::from_utf8(bytes) else {
        ScanDiagnostics::inc(&mut diagnostics.unrecognized_format);
        return false;
    };
    let Some(component) = recent_projects_component_body(xml) else {
        ScanDiagnostics::inc(&mut diagnostics.unrecognized_format);
        return false;
    };

    let mut paths = Vec::new();
    collect_tag_attributes(component, "<entry", "key", &mut paths, 128);
    for value in collection_option_values(component, "recentPaths") {
        paths.push(value);
    }

    let mut inserted = false;
    for raw_path in paths {
        let Some(path) = expand_jetbrains_path(&raw_path, home)
            .and_then(|path| validate_local_project_path(&path))
        else {
            ScanDiagnostics::inc(&mut diagnostics.rejected_paths);
            continue;
        };
        ScanDiagnostics::inc(&mut diagnostics.parsed_paths);
        inserted |= insert_project(
            projects,
            Project {
                provider,
                name: project_name(&path).unwrap_or_else(|| path.clone()),
                path,
                source: source.to_owned(),
                active_rank: 1,
                recent_order: None,
            },
        );
    }
    if diagnostics.parsed_paths == parsed_before {
        ScanDiagnostics::inc(&mut diagnostics.parsed_zero);
    }
    inserted
}

fn recent_projects_component_body(xml: &str) -> Option<&str> {
    [
        "RecentProjectsManager",
        "RecentDirectoryProjectsManager",
        "RecentProjectDirectoriesManager",
    ]
    .into_iter()
    .find_map(|name| component_body(xml, name))
}

fn component_body<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut offset = 0usize;
    while let Some(relative) = xml[offset..].find("<component") {
        let start = offset + relative;
        let open_end = xml[start..].find('>')? + start;
        let opening = &xml[start..=open_end];

        if xml_attr(opening, "name").as_deref() == Some(name) {
            let body_start = open_end + 1;
            let body_end = xml[body_start..].find("</component>")? + body_start;
            return Some(&xml[body_start..body_end]);
        }
        offset = open_end + 1;
    }
    None
}

fn collect_tag_attributes(
    body: &str,
    tag: &str,
    attribute: &str,
    output: &mut Vec<String>,
    limit: usize,
) {
    let mut offset = 0usize;
    while output.len() < limit {
        let Some(relative) = body[offset..].find(tag) else {
            break;
        };
        let start = offset + relative;
        let Some(end_relative) = body[start..].find('>') else {
            break;
        };
        let opening = &body[start..=start + end_relative];
        if let Some(value) = xml_attr(opening, attribute) {
            output.push(value);
        }
        offset = start + end_relative + 1;
    }
}

fn collection_option_values(body: &str, option_name: &str) -> Vec<String> {
    let marker = format!("name=\"{option_name}\"");
    let Some(marker_pos) = body.find(&marker) else {
        return Vec::new();
    };
    let Some(tag_end) = body[marker_pos..].find('>') else {
        return Vec::new();
    };
    let block_start = marker_pos + tag_end + 1;
    let Some(block_end) = body[block_start..].find("</option>") else {
        return Vec::new();
    };
    let mut values = Vec::new();
    collect_tag_attributes(
        &body[block_start..block_start + block_end],
        "<option",
        "value",
        &mut values,
        128,
    );
    values
}

fn xml_attr(tag: &str, attribute: &str) -> Option<String> {
    let needle = format!("{attribute}=\"");
    let mut offset = 0usize;
    while let Some(relative) = tag[offset..].find(&needle) {
        let start = offset + relative;
        let boundary = start == 0
            || tag[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        if boundary {
            let value_start = start + needle.len();
            let value_end = tag[value_start..].find('"')? + value_start;
            return Some(decode_xml_entities(&tag[value_start..value_end]));
        }
        offset = start + needle.len();
    }
    None
}

fn decode_xml_entities(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        rest = &rest[index..];
        let Some(end) = rest.find(';') else {
            output.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
            rest = &rest[end + 1..];
        } else {
            output.push('&');
            rest = &rest[1..];
        }
    }
    output.push_str(rest);
    output
}

fn expand_jetbrains_path(raw: &str, home: Option<&str>) -> Option<String> {
    let raw = raw.trim();
    if raw.to_ascii_lowercase().starts_with("file://") {
        return file_uri_to_path(raw);
    }
    if let Some(rest) = raw.strip_prefix("$USER_HOME$") {
        return join_home_path(home?, rest);
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return join_home_path(home?, rest);
    }
    Some(normalize_path(raw))
}

pub(crate) fn file_uri_to_path(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.len() < 7 || !uri.as_bytes()[..7].eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let raw = uri[7..].split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(raw)?;
    let decoded = if let Some((host, rest)) = decoded.split_once('/')
        && host.eq_ignore_ascii_case("localhost")
    {
        format!("/{rest}")
    } else {
        decoded
    };
    if let Some(local) = decoded.strip_prefix('/') {
        if is_windows_drive_path(local.as_bytes()) {
            return Some(normalize_windows_path(local));
        }
        if decoded.starts_with("//") {
            return Some(normalize_windows_path(&decoded));
        }
        (!decoded.is_empty()).then(|| normalize_posix_path(&decoded))
    } else if !decoded.is_empty() {
        Some(normalize_windows_path(&format!("//{decoded}")))
    } else {
        None
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_value(high)? << 4) | hex_value(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn normalize_windows_path(path: &str) -> String {
    let mut normalized = path.trim().replace('/', "\\");
    while normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    normalized
}

fn normalize_posix_path(path: &str) -> String {
    let mut normalized = String::with_capacity(path.len());
    let mut previous_slash = false;
    for character in path.trim().chars() {
        if character == '/' {
            if !previous_slash {
                normalized.push('/');
            }
            previous_slash = true;
        } else {
            normalized.push(character);
            previous_slash = false;
        }
    }
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    normalized
}

fn normalize_path(path: &str) -> String {
    if looks_like_windows_path(path) {
        normalize_windows_path(path)
    } else {
        normalize_posix_path(path)
    }
}

pub(crate) fn looks_like_windows_path(path: &str) -> bool {
    is_windows_drive_path(path.as_bytes())
        || path.starts_with("\\\\")
        || path.starts_with("//")
        || (!path.starts_with('/') && path.contains('\\'))
}

fn is_windows_drive_path(bytes: &[u8]) -> bool {
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

pub(crate) fn join_home_path(home: &str, rest: &str) -> Option<String> {
    let home = home.trim_end_matches(['/', '\\']);
    let rest = rest.trim_start_matches(['/', '\\']);
    if home.is_empty() || rest.is_empty() {
        return None;
    }
    let separator = if looks_like_windows_path(home) {
        '\\'
    } else {
        '/'
    };
    Some(normalize_path(&format!("{home}{separator}{rest}")))
}

pub(crate) fn local_home_dir() -> Option<String> {
    let variables: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };
    variables.iter().find_map(|name| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
}

pub(crate) fn validate_project_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.chars().any(char::is_control) {
        return None;
    }
    let normalized = normalize_path(path);
    let bytes = normalized.as_bytes();
    let drive_path =
        bytes.len() >= 4 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let unc_path = normalized.starts_with("\\\\")
        && normalized[2..]
            .split('\\')
            .filter(|part| !part.is_empty())
            .count()
            >= 2;
    let posix_path = normalized.starts_with('/') && normalized.len() > 1;
    (drive_path || unc_path || posix_path).then_some(normalized)
}

/// Strict local-only project path validation used for every discovered
/// candidate before metadata materialization. Rejects UNC, WSL, verbatim,
/// URI, relative, `..`, control, replacement-character and overlong paths.
pub(crate) fn validate_local_project_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.contains('\u{FFFD}')
        || path.contains("://")
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return None;
    }
    let normalized = normalize_path(path);
    if normalized.starts_with("\\\\") || normalized.starts_with("//") {
        return None;
    }
    let bytes = normalized.as_bytes();
    let drive_path =
        bytes.len() >= 4 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let posix_path = normalized.starts_with('/') && normalized.len() > 1;
    (drive_path || posix_path).then_some(normalized)
}

pub(crate) fn normalize_sublime_session_path(raw: &str, windows_style: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) || trimmed.contains('\u{FFFD}') {
        return None;
    }
    let candidate = if windows_style {
        if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
            return None;
        }
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b'/'
        {
            let drive = bytes[1] as char;
            format!("{drive}:\\{}", &trimmed[3..])
        } else if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\')
        {
            trimmed.to_owned()
        } else {
            return None;
        }
    } else {
        if !trimmed.starts_with('/') || trimmed.starts_with("//") {
            return None;
        }
        trimmed.to_owned()
    };
    validate_local_project_path(&candidate)
}

pub(crate) fn project_name(path: &str) -> Option<String> {
    let leaf = path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())?
        .trim();
    if leaf.is_empty() {
        return None;
    }
    let lower = leaf.to_ascii_lowercase();
    let name = if lower.ends_with(".code-workspace") {
        &leaf[..leaf.len() - ".code-workspace".len()]
    } else if lower.ends_with(".sublime-project") {
        &leaf[..leaf.len() - ".sublime-project".len()]
    } else {
        leaf
    };
    (!name.is_empty()).then(|| name.to_owned())
}

fn project_identity_path(path: &str) -> String {
    let normalized = normalize_path(path);
    if looks_like_windows_path(&normalized) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

fn insert_project(projects: &mut ProjectMap, project: Project) -> bool {
    if project.name.is_empty() || project.path.is_empty() {
        return false;
    }
    let key = (project.provider.id, project_identity_path(&project.path));
    match projects.get_mut(&key) {
        Some(existing) => {
            if project.active_rank > existing.active_rank {
                existing.active_rank = project.active_rank;
                existing.source = project.source;
            }
            existing.recent_order = merge_recent_order(existing.recent_order, project.recent_order);
            false
        }
        None => {
            projects.insert(key, project);
            true
        }
    }
}

fn merge_recent_order(existing: Option<u16>, incoming: Option<u16>) -> Option<u16> {
    match (existing, incoming) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(existing), None) => Some(existing),
        (None, Some(incoming)) => Some(incoming),
        (None, None) => None,
    }
}

fn recent_order_key(project: &Project) -> u16 {
    project.recent_order.unwrap_or(u16::MAX)
}

fn project_order(left: &Project, right: &Project) -> Ordering {
    right
        .active_rank
        .cmp(&left.active_rank)
        .then_with(|| recent_order_key(left).cmp(&recent_order_key(right)))
        .then_with(|| left.name.cmp(&right.name))
        .then_with(|| left.path.cmp(&right.path))
        .then_with(|| left.provider.id.cmp(right.provider.id))
}

#[cfg(test)]
pub(crate) fn select_projects(
    projects: &[Project],
    scope_id: &str,
    query: &str,
    limit: u16,
) -> Vec<Project> {
    select_projects_with_diagnostics(projects, scope_id, query, limit).0
}

pub(crate) fn select_projects_with_diagnostics(
    projects: &[Project],
    scope_id: &str,
    query: &str,
    limit: u16,
) -> (Vec<Project>, QueryDiagnostics) {
    let scanned_projects = projects.len();
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let limit = usize::from(limit.clamp(1, 50));
    let mut ranked: Vec<_> = projects
        .iter()
        .filter(|project| project.provider.scope_matches(scope_id))
        .filter_map(|project| {
            let score = search_score(project, &tokens)?;
            Some((score, project))
        })
        .collect();
    ranked.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| project_order(left, right))
    });
    let selected: Vec<Project> = ranked
        .into_iter()
        .take(limit)
        .map(|(_, project)| project.clone())
        .collect();
    let query_diagnostics = QueryDiagnostics {
        scanned_projects,
        selected_projects: selected.len(),
        filtered_out: scanned_projects.saturating_sub(selected.len()),
    };
    (selected, query_diagnostics)
}

fn search_score(project: &Project, tokens: &[String]) -> Option<i32> {
    if tokens.is_empty() {
        return Some(100 + i32::from(project.active_rank));
    }
    let name = project.name.to_lowercase();
    let path = project.path.replace('\\', "/").to_lowercase();
    let components: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    let provider_text = format!(
        "{} {} {}",
        project.provider.id, project.provider.label, project.source
    )
    .to_lowercase();
    let mut total = 0;
    for token in tokens {
        let score = if name == *token {
            120
        } else if name.starts_with(token) {
            95
        } else if name.contains(token) {
            75
        } else if components.contains(&token.as_str()) {
            65
        } else if path.contains(token) {
            45
        } else if provider_text.contains(token) {
            25
        } else {
            return None;
        };
        total += score;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeSet, HashMap};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use rusqlite::Connection;

    use super::*;
    use crate::ProjectHost;
    use crate::providers::{provider_by_id, providers};
    use crate::vscdb::MAX_RECENT_VALUE_BYTES;
    use pipit_plugin_sdk::host::{FileEntry, WindowInfo};

    static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(1);
    type DbSetup = Box<dyn FnOnce(&Path)>;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pipit-ide-projects-{label}-{}-{}",
                std::process::id(),
                NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn create_recent_db(path: &Path) -> Connection {
        let connection = Connection::open(path).expect("create state.vscdb");
        connection
            .execute_batch(
                "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
            )
            .expect("create ItemTable");
        connection
    }

    fn write_recent_json(connection: &Connection, value: &str) {
        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', ?1)",
                rusqlite::params![value],
            )
            .expect("write recent paths");
    }

    fn recent_db(dir: &TempDir, name: &str, value: &str) -> String {
        let path = dir.path().join(name);
        let connection = create_recent_db(&path);
        write_recent_json(&connection, value);
        path.to_string_lossy().into_owned()
    }

    fn shared_candidate(provider_id: &str) -> String {
        vscode_shared_state_path(provider_by_id(provider_id).unwrap()).expect("shared candidate")
    }

    fn global_candidate(provider_id: &str, root_index: usize) -> String {
        vscode_global_state_paths(provider_by_id(provider_id).unwrap())
            .into_iter()
            .nth(root_index)
            .expect("global candidate")
    }

    fn legacy_storage(active_path: &str, legacy_path: &str) -> Vec<u8> {
        format!(
            r#"{{"windowsState":{{"lastActiveWindow":{{"folder":"file://{}"}}}},"openedPathsList":{{"entries":[{{"folderUri":"file://{}"}}]}}}}"#,
            active_path.replace(' ', "%20"),
            legacy_path.replace(' ', "%20")
        )
        .into_bytes()
    }

    #[derive(Default)]
    struct TestHost {
        files: HashMap<String, Vec<u8>>,
        listings: HashMap<String, Vec<FileEntry>>,
        read_errors: HashMap<String, String>,
        list_errors: HashMap<String, String>,
        fallback_error: Option<String>,
        home_override: Option<String>,
        path_service: bool,
        db_files: HashMap<String, String>,
        db_errors: HashMap<String, String>,
        db_resolutions: RefCell<Vec<String>>,
        metadata: HashMap<String, EntryMetadata>,
        metadata_calls: RefCell<usize>,
        reads: RefCell<Vec<String>>,
        range_reads: RefCell<Vec<(String, u64, u32)>>,
    }

    impl TestHost {
        fn with_db_paths(entries: impl IntoIterator<Item = (String, String)>) -> Self {
            Self {
                path_service: true,
                db_files: entries.into_iter().collect(),
                ..Self::default()
            }
        }

        fn resolved_db_candidates(&self) -> Vec<String> {
            self.db_resolutions.borrow().clone()
        }
    }

    impl ProjectHost for TestHost {
        fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
            if let Some(error) = self.read_errors.get(path) {
                return Err(error.clone());
            }
            if let Some(bytes) = self.files.get(path) {
                self.reads.borrow_mut().push(path.to_owned());
                return Ok(bytes.clone());
            }
            if let Some(error) = &self.fallback_error {
                return Err(error.clone());
            }
            Err("missing".to_owned())
        }

        fn read_file_range(
            &self,
            path: &str,
            offset: u64,
            max_bytes: u32,
        ) -> Result<Vec<u8>, String> {
            self.range_reads
                .borrow_mut()
                .push((path.to_owned(), offset, max_bytes));
            if let Some(error) = self.read_errors.get(path) {
                return Err(error.clone());
            }
            if let Some(bytes) = self.files.get(path) {
                let start = usize::try_from(offset).unwrap_or(usize::MAX);
                if start >= bytes.len() {
                    return Ok(Vec::new());
                }
                let end = start
                    .saturating_add(usize::try_from(max_bytes).unwrap_or(usize::MAX))
                    .min(bytes.len());
                return Ok(bytes[start..end].to_vec());
            }
            if let Some(error) = &self.fallback_error {
                return Err(error.clone());
            }
            Err("missing".to_owned())
        }

        fn metadata(&self, path: &str) -> EntryMetadata {
            *self.metadata_calls.borrow_mut() += 1;
            if let Some(metadata) = self.metadata.get(path) {
                return *metadata;
            }
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".sublime_session") {
                EntryMetadata::File {
                    len: self.files.get(path).map_or(0, |bytes| bytes.len() as u64),
                }
            } else if lower.ends_with(".code-workspace") || lower.ends_with(".sublime-project") {
                EntryMetadata::File { len: 64 }
            } else {
                EntryMetadata::Directory
            }
        }

        fn list_files(&self, path: &str) -> Result<Vec<FileEntry>, String> {
            if let Some(error) = self.list_errors.get(path) {
                return Err(error.clone());
            }
            if let Some(entries) = self.listings.get(path) {
                return Ok(entries.clone());
            }
            if let Some(error) = &self.fallback_error {
                return Err(error.clone());
            }
            Err("missing".to_owned())
        }

        fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
            Ok(Vec::new())
        }

        fn control_window(&self, _hwnd: i64, _expected_title: &str) -> Result<(), String> {
            Ok(())
        }

        fn spawn_process(&self, _program: &str, _args: &[String]) -> Result<(), String> {
            Ok(())
        }

        fn setting(&self, _key: &str) -> Option<String> {
            None
        }

        fn home(&self) -> Option<String> {
            self.home_override.clone().or_else(super::local_home_dir)
        }

        fn path_service_available(&self) -> bool {
            self.path_service
        }

        fn resolve_read_path(&self, path: &str) -> Result<String, String> {
            if !self.path_service {
                return Err("host path service unavailable".to_owned());
            }
            self.db_resolutions.borrow_mut().push(path.to_owned());
            if let Some(error) = self.db_errors.get(path) {
                return Err(error.clone());
            }
            self.db_files
                .get(path)
                .cloned()
                .ok_or_else(|| format!("path does not exist or is inaccessible: `{path}`"))
        }
    }

    fn projects_for(projects: &[Project], provider_id: &str) -> Vec<Project> {
        projects
            .iter()
            .filter(|project| project.provider.id == provider_id)
            .cloned()
            .collect()
    }

    fn project_paths(projects: &[Project]) -> BTreeSet<String> {
        projects
            .iter()
            .map(|project| project.path.clone())
            .collect()
    }

    fn file_entry(path: &str) -> FileEntry {
        FileEntry {
            path: path.to_owned(),
            is_directory: false,
            size: 128,
            modified_unix_ms: 0,
        }
    }

    fn vscode_storage_host(entries: impl IntoIterator<Item = (String, String)>) -> TestHost {
        let mut host = TestHost::with_db_paths(entries);
        host.files.insert(
            "~/AppData/Roaming/Code/User/globalStorage/storage.json".to_owned(),
            legacy_storage(
                "/Users/alice/Projects/Active",
                "/Users/alice/Projects/Legacy",
            ),
        );
        host
    }

    fn scan_with_shared_db(
        label: &str,
        setup: impl FnOnce(&Path),
    ) -> (Vec<Project>, ScanDiagnostics, TestHost) {
        let dir = TempDir::new(label);
        let shared = dir.path().join("shared.vscdb");
        setup(&shared);
        let global = recent_db(
            &dir,
            "global.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/StaleGlobal"}]}"#,
        );
        let host = vscode_storage_host([
            (
                shared_candidate("vscode"),
                shared.to_string_lossy().into_owned(),
            ),
            (global_candidate("vscode", 0), global),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        (projects, diagnostics, host)
    }

    fn project(provider: &str, name: &str, path: &str) -> Project {
        let provider = provider_by_id(provider).expect("known provider");
        Project {
            provider,
            name: name.to_owned(),
            path: path.to_owned(),
            source: provider.label.to_owned(),
            active_rank: 1,
            recent_order: None,
        }
    }

    #[test]
    fn decodes_local_and_unc_file_uris() {
        assert_eq!(
            file_uri_to_path("file:///d%3A/code/My%20App").as_deref(),
            Some("d:\\code\\My App")
        );
        assert_eq!(
            file_uri_to_path("FILE:///D:/code/pipit").as_deref(),
            Some("D:\\code\\pipit")
        );
        assert_eq!(
            file_uri_to_path("file://server/share/My%20Project").as_deref(),
            Some("\\\\server\\share\\My Project")
        );
        assert_eq!(
            file_uri_to_path("file:///Users/Test/My%20App").as_deref(),
            Some("/Users/Test/My App")
        );
        assert_eq!(file_uri_to_path("vscode-remote://ssh-remote/a"), None);
    }

    #[test]
    fn parses_vscode_recent_folders_and_workspace_files() {
        let storage = br#"{
            "windowsState": {
                "lastActiveWindow": {"folder": "file:///d%3A/code/pipit"},
                "openedWindows": [
                    {"workspaceIdentifier": {"configPath": "file:///d%3A/code/demo.code-workspace"}},
                    {"folder": "vscode-remote://ssh-remote/demo"}
                ]
            },
            "profileAssociations": {
                "workspaces": {
                    "file:///d%3A/code/pipit": {},
                    "file:///d%3A/code/other": {}
                }
            }
        }"#;
        let mut projects = ProjectMap::new();
        let vscode = provider_by_id("vscode").unwrap();
        parse_vscode_storage(storage, vscode, &mut projects);
        let projects: Vec<_> = projects.into_values().collect();
        assert_eq!(projects.len(), 3);
        assert!(projects.iter().any(|project| project.name == "pipit"
            && project.path == "d:\\code\\pipit"
            && project.active_rank == 2
            && project.provider.id == "vscode"));
        assert!(projects.iter().any(
            |project| project.name == "demo" && project.path == "d:\\code\\demo.code-workspace"
        ));
    }

    #[test]
    fn same_path_in_different_providers_stays_separate_and_dedups_per_provider() {
        let storage = br#"{
            "windowsState": {
                "lastActiveWindow": {"folder": "file:///d%3A/code/shared"}
            }
        }"#;
        let mut projects = ProjectMap::new();
        let vscode = provider_by_id("vscode").unwrap();
        let insiders = provider_by_id("vscode-insiders").unwrap();
        parse_vscode_storage(storage, vscode, &mut projects);
        parse_vscode_storage(storage, vscode, &mut projects);
        parse_vscode_storage(storage, insiders, &mut projects);
        assert_eq!(projects.len(), 2);
        let providers: Vec<_> = projects
            .values()
            .map(|project| project.provider.id)
            .collect();
        assert!(providers.contains(&"vscode"));
        assert!(providers.contains(&"vscode-insiders"));

        insert_project(
            &mut projects,
            project("pycharm", "shared", r"D:\code\shared"),
        );
        insert_project(&mut projects, project("idea", "shared", r"D:\code\shared"));
        assert_eq!(projects.len(), 4);
    }

    #[test]
    fn parses_jetbrains_recent_entries_with_home_and_entities() {
        let xml = br#"<application>
          <component name="RecentProjectsManager">
            <option name="additionalInfo">
              <map><entry key="$USER_HOME$/IdeaProjects/alpha"><value/></entry></map>
            </option>
            <option name="recentPaths">
              <list>
                <option value="$USER_HOME$/IdeaProjects/beta &amp; one" />
                <option value="$USER_HOME$/IdeaProjects/alpha" />
              </list>
            </option>
          </component>
        </application>"#;
        let mut projects = ProjectMap::new();
        let idea = provider_by_id("idea").unwrap();
        parse_jetbrains_xml(
            xml,
            Some(r"C:\Users\Test"),
            idea,
            "IntelliJ IDEA 2025.3",
            &mut projects,
        );
        let projects: Vec<_> = projects.into_values().collect();
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().any(|project| {
            project.path == r"C:\Users\Test\IdeaProjects\beta & one"
                && project.source == "IntelliJ IDEA 2025.3"
                && project.provider.id == "idea"
        }));

        let mut mac_projects = ProjectMap::new();
        parse_jetbrains_xml(
            xml,
            Some("/Users/Test"),
            idea,
            "IntelliJ IDEA 2025.3",
            &mut mac_projects,
        );
        assert!(
            mac_projects
                .into_values()
                .any(|project| project.path == "/Users/Test/IdeaProjects/beta & one")
        );
    }

    #[test]
    fn jetbrains_paths_must_belong_to_a_known_product_directory() {
        assert_eq!(
            jetbrains_config_for_path(
                r"C:\Users\Test\AppData\Roaming\JetBrains\IntelliJIdea2025.3\options\recentProjects.xml"
            )
            .map(|(provider, prefix, version)| (provider.id, prefix.source_label, version)),
            Some(("idea", "IntelliJ IDEA", "2025.3"))
        );
        assert_eq!(
            jetbrains_config_for_path(
                "/Users/Test/Library/Application Support/JetBrains/PyCharmCE2025.1/options/recentProjectDirectories.xml"
            )
            .map(|(provider, prefix, version)| (provider.id, prefix.source_label, version)),
            Some(("pycharm", "PyCharm Community", "2025.1"))
        );
        assert!(
            jetbrains_config_for_path(
                r"C:\Users\Test\AppData\Roaming\JetBrains\UnknownIDE2025.1\options\recentProjects.xml"
            )
            .is_none()
        );
        assert!(
            jetbrains_config_for_path(
                r"C:\Users\Test\AppData\Roaming\JetBrains\IntelliJIdea2025.3\recentProjects.xml"
            )
            .is_none()
        );
        assert_eq!(
            jetbrains_config_for_path(
                r"C:\Users\options\AppData\Roaming\JetBrains\IntelliJIdea2025.3\options\recentProjects.xml"
            )
            .map(|(provider, prefix, version)| (provider.id, prefix.source_label, version)),
            Some(("idea", "IntelliJ IDEA", "2025.3"))
        );
        assert_eq!(
            jetbrains_config_for_path(
                r"C:\Users\options\AppData\Roaming\JetBrains\PyCharmCE2025.1\options\recentProjectDirectories.xml"
            )
            .map(|(provider, prefix, version)| (provider.id, prefix.source_label, version)),
            Some(("pycharm", "PyCharm Community", "2025.1"))
        );
        assert_eq!(
            jetbrains_config_for_path(
                r"C:\Users\JetBrains\options\JetBrains\RubyMine2025.1\options\recentProjects.xml"
            )
            .map(|(provider, prefix, version)| (
                provider.id,
                prefix.source_label,
                version
            )),
            Some(("rubymine", "RubyMine", "2025.1"))
        );
        assert_eq!(jetbrains_file_rank("x/options/recentProjects.xml"), Some(0));
        assert_eq!(
            jetbrains_file_rank("x/options/RecentProjectDirectories.XML"),
            Some(1)
        );
        assert_eq!(jetbrains_file_rank("x/options/other.xml"), None);
    }

    fn jetbrains_candidate(prefix: &str, version: &str, file: &str) -> JetBrainsCandidate {
        let path =
            format!(r"C:\Users\Test\AppData\Roaming\JetBrains\{prefix}{version}\options\{file}");
        let file_rank = jetbrains_file_rank(&path).expect("recent file");
        let (provider, config_prefix, parsed_version) =
            jetbrains_config_for_path(&path).expect("known config");
        let version = parsed_version.to_owned();
        JetBrainsCandidate {
            path,
            provider,
            config_prefix: config_prefix.prefix,
            source: format!("{} {version}", config_prefix.source_label),
            version,
            file_rank,
        }
    }

    #[test]
    fn jetbrains_scan_plan_is_fair_versioned_and_order_independent() {
        let prefixes = [
            "IntelliJIdea",
            "PyCharm",
            "WebStorm",
            "GoLand",
            "CLion",
            "Rider",
            "RustRover",
            "PhpStorm",
            "DataGrip",
            "RubyMine",
        ];
        let mut candidates = Vec::new();
        for prefix in prefixes {
            for version in ["2024.3", "2025.1"] {
                for file in ["recentProjects.xml", "recentProjectDirectories.xml"] {
                    candidates.push(jetbrains_candidate(prefix, version, file));
                }
            }
        }
        assert_eq!(candidates.len(), 40);

        let plan = plan_jetbrains_scans(candidates.clone());
        assert_eq!(plan.len(), MAX_JETBRAINS_XML_FILES);
        for prefix in prefixes {
            let first = plan
                .iter()
                .find(|candidate| candidate.path.contains(&format!("JetBrains\\{prefix}")))
                .unwrap_or_else(|| panic!("missing {prefix}"));
            assert_eq!(first.version, "2025.1", "{prefix}");
            assert_eq!(first.file_rank, 0, "{prefix}");
            assert_eq!(
                first.path.rsplit('\\').next(),
                Some("recentProjects.xml"),
                "{prefix}"
            );
        }

        let mut reversed = candidates;
        reversed.reverse();
        assert_eq!(plan_jetbrains_scans(reversed), plan);

        let mut same_version = vec![
            jetbrains_candidate("PyCharmCE", "2025.1", "recentProjects.xml"),
            jetbrains_candidate("PyCharm", "2025.1", "recentProjects.xml"),
        ];
        let ordered = plan_jetbrains_scans(same_version.clone());
        assert_eq!(ordered.len(), 2);
        assert_eq!(
            ordered[0].provider.id, ordered[1].provider.id,
            "package name suffixes keep the same provider"
        );
        assert_eq!(
            ordered
                .iter()
                .map(|candidate| candidate.config_prefix)
                .collect::<Vec<_>>(),
            ["PyCharm", "PyCharmCE"]
        );
        same_version.reverse();
        assert_eq!(plan_jetbrains_scans(same_version), ordered);

        let mut numeric = vec![
            jetbrains_candidate("RustRover", "2025.9", "recentProjects.xml"),
            jetbrains_candidate("RustRover", "2025.10", "recentProjects.xml"),
        ];
        let ordered = plan_jetbrains_scans(numeric.clone());
        assert_eq!(ordered[0].version, "2025.10");
        numeric.reverse();
        assert_eq!(plan_jetbrains_scans(numeric), ordered);
    }

    #[test]
    fn ranks_name_matches_above_path_matches_and_filters_scopes() {
        let projects = vec![
            project("vscode", "pipit", r"D:\code\pipit"),
            project("vscode", "other", r"D:\code\pipit\tools"),
            project("idea", "pipit-idea", r"D:\idea\pipit-idea"),
        ];
        let result = select_projects(&projects, "ide-projects", "pipit", 10);
        assert_eq!(result[0].name, "pipit");
        assert_eq!(result.len(), 3);

        let vscode = select_projects(&projects, "vscode", "", 10);
        assert_eq!(vscode.len(), 2);
        assert!(vscode.iter().all(|project| project.provider.id == "vscode"));
    }

    #[test]
    fn scopes_and_provider_text_filter_results() {
        let projects = vec![
            project("vscode", "shared", r"D:\code\shared"),
            project("vscode-insiders", "shared", r"D:\code\shared"),
            project("vscodium", "shared", r"D:\code\shared"),
            project("idea", "shared", r"D:\code\shared"),
            project("pycharm", "shared", r"D:\code\shared"),
            project("webstorm", "shared", r"D:\code\shared"),
        ];
        assert_eq!(select_projects(&projects, "ide-projects", "", 20).len(), 6);
        assert_eq!(select_projects(&projects, "vscode", "", 20).len(), 3);
        let idea_scope = select_projects(&projects, "idea", "", 20);
        assert_eq!(idea_scope.len(), 1);
        assert_eq!(idea_scope[0].provider.id, "idea");
        let jetbrains_scope = select_projects(&projects, "jetbrains", "", 20);
        assert_eq!(jetbrains_scope.len(), 3);
        assert!(
            jetbrains_scope
                .iter()
                .all(|project| project.provider.is_jetbrains())
        );

        let by_id = select_projects(&projects, "ide-projects", "pycharm", 20);
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].provider.id, "pycharm");
        let by_label = select_projects(&projects, "ide-projects", "WebStorm", 20);
        assert_eq!(by_label.len(), 1);
        assert_eq!(by_label[0].provider.id, "webstorm");
        let by_source = select_projects(&projects, "ide-projects", "intellij idea", 20);
        assert_eq!(by_source.len(), 1);
        assert_eq!(by_source[0].provider.id, "idea");
    }

    #[test]
    fn ordering_is_stable_for_identical_names_and_paths() {
        let mut projects = vec![
            project("pycharm", "same", r"D:\code\same"),
            project("idea", "same", r"D:\code\same"),
            project("vscodium", "same", r"D:\code\same"),
            project("vscode", "same", r"D:\code\same"),
        ];
        let ids = |projects: &[Project]| {
            select_projects(projects, "ide-projects", "", 20)
                .into_iter()
                .map(|project| project.provider.id)
                .collect::<Vec<_>>()
        };
        let first = ids(&projects);
        assert_eq!(first, ["idea", "pycharm", "vscode", "vscodium"]);
        projects.reverse();
        assert_eq!(ids(&projects), first);
    }

    #[test]
    fn ordering_prefers_exact_name() {
        let mut low = project("vscode", "my-pipit-tools", r"D:\x");
        let high = project("vscode", "pipit", r"D:\y");
        low.active_rank = 9;
        let result = select_projects(&[low, high], "ide-projects", "pipit", 2);
        assert_eq!(result[0].name, "pipit");
        assert_eq!(search_score(&result[0], &["pipit".to_owned()]), Some(120));
    }

    #[test]
    fn rejects_non_absolute_project_paths() {
        assert_eq!(validate_project_path("relative\\project"), None);
        assert_eq!(validate_project_path("relative/project"), None);
        assert_eq!(validate_project_path("C:\\project\nnext"), None);
        assert_eq!(
            validate_project_path(&format!("/{}", "a".repeat(1024))),
            None
        );
        assert_eq!(
            validate_project_path("C:\\project").as_deref(),
            Some("C:\\project")
        );
        assert_eq!(
            validate_project_path("\\\\server\\share\\project").as_deref(),
            Some("\\\\server\\share\\project")
        );
        assert_eq!(
            validate_project_path("/Users/Test/project/").as_deref(),
            Some("/Users/Test/project")
        );
    }

    #[test]
    fn project_name_strips_workspace_extension_only() {
        assert_eq!(
            project_name(r"D:\code\demo.code-workspace").as_deref(),
            Some("demo")
        );
        assert_eq!(
            project_name(r"D:\code\dotted.project").as_deref(),
            Some("dotted.project")
        );
    }

    #[test]
    fn decodes_localhost_uri_collapses_slashes_and_rejects_malformed_utf8_boundary() {
        assert_eq!(
            file_uri_to_path("file://localhost/Users/Test/My%20App").as_deref(),
            Some("/Users/Test/My App")
        );
        assert_eq!(
            file_uri_to_path("file:///Users//Test///My%20App/").as_deref(),
            Some("/Users/Test/My App")
        );
        assert_eq!(file_uri_to_path("file:/\u{4e2d}"), None);
        assert_eq!(
            file_uri_to_path("file:///Users/Test/%E4%B8%AD%E6%96%87").as_deref(),
            Some("/Users/Test/中文")
        );
    }

    #[test]
    fn posix_paths_preserve_case_while_windows_paths_still_dedup_case_insensitively() {
        let mut projects = ProjectMap::new();
        insert_project(&mut projects, project("vscode", "App", "/Users/alice/App"));
        insert_project(&mut projects, project("vscode", "app", "/Users/alice/app"));
        insert_project(&mut projects, project("vscode", "App", "/Users/alice/App"));
        assert_eq!(projects.len(), 2);
        let values: Vec<_> = projects.values().cloned().collect();
        let results = select_projects(&values, "ide-projects", "APP", 10);
        assert_eq!(results.len(), 2);
        let mut paths: Vec<_> = results.iter().map(|p| p.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["/Users/alice/App", "/Users/alice/app"]);

        insert_project(&mut projects, project("vscode", "App", r"D:\work\App"));
        insert_project(&mut projects, project("vscode", "app", r"d:\work\app"));
        let windows: Vec<_> = projects
            .values()
            .filter(|project| looks_like_windows_path(&project.path))
            .collect();
        assert_eq!(windows.len(), 1);
    }

    #[test]
    fn macos_vscode_fixtures_cover_products_spaces_workspaces_and_remote_exclusion() {
        let storage = br#"{
            "windowsState": {
                "lastActiveWindow": {"folder": "file:///Users/alice/My%20Projects/App%20One"},
                "openedWindows": [
                    {"workspaceIdentifier": {"configPath": "file:///Users/alice/workspaces/demo%20space.code-workspace"}},
                    {"configPath": "file:///Users/alice/My%20Projects/App%20Two/"},
                    {"folder": "file:///Users/alice/My%20Projects/App%20One"},
                    {"folder": "vscode-remote://ssh-remote+host/Users/alice/remote"},
                    {"folder": "vscode-remote://wsl+Ubuntu/Users/alice/wsl"},
                    {"folder": "file:///Users/alice/bad%ZZ"},
                    {"folder": "relative/not-absolute"}
                ]
            },
            "profileAssociations": {
                "workspaces": {
                    "file:///Users/alice/My%20Projects/App%20One": {},
                    "file:///Users/alice/My%20Projects/App%20Two": {},
                    "file:///Users/alice/My%20Projects/App%20Three": {},
                    "vscode-remote://ssh-remote+host/Users/alice/remote": {}
                }
            },
            "backupWorkspaces": {
                "workspaces": [
                    {"workspaceIdentifier": {"configPath": "file:///Users/alice/My%20Projects/Backup%20App.code-workspace"}},
                    {"folder": "vscode-remote://dev-container+abc/Users/alice/container"}
                ]
            }
        }"#;
        let mut host = TestHost::default();
        for directory in ["Code", "Code - Insiders", "VSCodium"] {
            host.files.insert(
                format!(
                    "~/Library/Application Support/{directory}/User/globalStorage/storage.json"
                ),
                storage.to_vec(),
            );
        }
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        assert_eq!(diagnostics.projects, 15, "{diagnostics:?}");
        assert_eq!(diagnostics.rejected_paths, 18);
        assert_eq!(diagnostics.parsed_zero, 0);
        assert_eq!(diagnostics.unrecognized_format, 0);
        for provider_id in ["vscode", "vscode-insiders", "vscodium"] {
            let provider_projects: Vec<_> = projects
                .iter()
                .filter(|project| project.provider.id == provider_id)
                .collect();
            assert_eq!(
                provider_projects.len(),
                5,
                "{provider_id}: {provider_projects:?}"
            );
            let paths: BTreeSet<_> = provider_projects
                .iter()
                .map(|project| project.path.as_str())
                .collect();
            assert_eq!(
                paths,
                BTreeSet::from([
                    "/Users/alice/My Projects/App One",
                    "/Users/alice/My Projects/App Two",
                    "/Users/alice/My Projects/App Three",
                    "/Users/alice/My Projects/Backup App.code-workspace",
                    "/Users/alice/workspaces/demo space.code-workspace",
                ])
            );
            let names: BTreeSet<_> = provider_projects
                .iter()
                .map(|project| project.name.as_str())
                .collect();
            assert!(names.contains("demo space"));
            assert!(names.contains("Backup App"));
            assert!(provider_projects.iter().any(|project| {
                project.path == "/Users/alice/My Projects/App One" && project.active_rank == 2
            }));
            assert!(provider_projects.iter().all(|project| {
                !project.path.contains("remote") && !project.path.contains("wsl")
            }));
        }
    }

    #[test]
    fn parses_legacy_opened_paths_list_and_backup_folders() {
        let storage = br#"{
            "openedPathsList": {
                "entries": [
                    {"folderUri": "file:///Users/alice/Opened"},
                    {"workspace": {"id": "abc", "configPath": "file:///Users/alice/Opened.code-workspace"}},
                    {"fileUri": "file:///Users/alice/Opened/readme.md"},
                    {"folderUri": "vscode-remote://ssh-remote+host/Users/alice/remote"}
                ],
                "workspaces3": ["file:///Users/alice/Legacy"]
            },
            "backupWorkspaces": {
                "folders": [
                    {"folder": "file:///Users/alice/Backup%20Folder"}
                ]
            }
        }"#;
        let mut projects = ProjectMap::new();
        let mut diagnostics = ScanDiagnostics::default();
        let vscode = provider_by_id("vscode").unwrap();
        parse_vscode_storage_contents(storage, vscode, true, &mut projects, &mut diagnostics);
        let paths: BTreeSet<_> = projects
            .values()
            .map(|project| project.path.as_str())
            .collect();
        assert_eq!(
            paths,
            BTreeSet::from([
                "/Users/alice/Backup Folder",
                "/Users/alice/Legacy",
                "/Users/alice/Opened",
                "/Users/alice/Opened.code-workspace",
            ])
        );
        assert_eq!(diagnostics.rejected_paths, 1);
        assert_eq!(diagnostics.parsed_zero, 0);
        assert_eq!(diagnostics.unrecognized_format, 0);
    }

    #[test]
    fn macos_jetbrains_fixtures_cover_products_home_entities_and_directory_manager() {
        let mac_root = "~/Library/Application Support/JetBrains";
        let idea_path = format!("{mac_root}/IntelliJIdea2025.3/options/recentProjects.xml");
        let idea_xml = br#"<application>
          <component name="RecentProjectsManager">
            <option name="additionalInfo">
              <map>
                <entry key="$USER_HOME$/Projects/Alpha &amp; Co"><value/></entry>
                <entry key="file:///Users/alice/My%20Projects/Beta%20Workspace"><value/></entry>
                <entry key="vscode-remote://ssh-remote+host/Users/alice/remote"><value/></entry>
              </map>
            </option>
            <option name="recentPaths">
              <list>
                <option value="$USER_HOME$/Projects/Alpha &amp; Co" />
                <option value="$USER_HOME$/Projects/Gamma" />
              </list>
            </option>
          </component>
        </application>"#;
        let pycharm_path =
            format!("{mac_root}/PyCharmCE2025.1/options/recentProjectDirectories.xml");
        let pycharm_xml = br#"<application>
          <component name="RecentDirectoryProjectsManager">
            <option name="recentPaths">
              <list>
                <option value="$USER_HOME$/Projects/Delta" />
                <option value="file:///Users/alice/Projects/Delta" />
              </list>
            </option>
          </component>
        </application>"#;
        let webstorm_path = format!("{mac_root}/WebStorm2025.1/options/recentProjects.xml");
        let webstorm_xml = br#"<application>
          <component name="RecentProjectsManager">
            <option name="recentPaths">
              <list>
                <option value="$USER_HOME$/Projects/Web &amp; Storm &apos;One&apos;" />
              </list>
            </option>
          </component>
        </application>"#;
        let rustrover_path =
            format!("{mac_root}/RustRover2025.10/options/recentProjectDirectories.xml");
        let rustrover_xml = br#"<application>
          <component name="RecentProjectDirectoriesManager">
            <option name="recentPaths">
              <list><option value="$USER_HOME$/Projects/Rover" /></list>
            </option>
          </component>
        </application>"#;
        let mut host = TestHost::default();
        for (path, bytes) in [
            (idea_path.clone(), idea_xml.as_slice()),
            (pycharm_path.clone(), pycharm_xml.as_slice()),
            (webstorm_path.clone(), webstorm_xml.as_slice()),
            (rustrover_path.clone(), rustrover_xml.as_slice()),
        ] {
            host.files.insert(path.clone(), bytes.to_vec());
        }
        host.listings.insert(
            mac_root.to_owned(),
            [idea_path, pycharm_path, webstorm_path, rustrover_path]
                .into_iter()
                .map(|path| FileEntry {
                    path,
                    is_directory: false,
                    size: 128,
                    modified_unix_ms: 0,
                })
                .collect(),
        );

        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        assert_eq!(diagnostics.projects, 6, "{projects:?}");
        assert_eq!(diagnostics.candidate_files, 4);
        assert_eq!(diagnostics.rejected_paths, 1);
        let paths: BTreeSet<_> = projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        assert_eq!(
            paths,
            BTreeSet::from([
                "/Users/alice/My Projects/Beta Workspace",
                "/Users/alice/Projects/Alpha & Co",
                "/Users/alice/Projects/Delta",
                "/Users/alice/Projects/Gamma",
                "/Users/alice/Projects/Rover",
                "/Users/alice/Projects/Web & Storm 'One'",
            ])
        );
        let by_path = |path: &str| {
            projects
                .iter()
                .find(|project| project.path == path)
                .unwrap_or_else(|| panic!("missing {path}"))
        };
        assert_eq!(
            by_path("/Users/alice/Projects/Delta").source,
            "PyCharm Community 2025.1"
        );
        assert_eq!(
            by_path("/Users/alice/Projects/Web & Storm 'One'").source,
            "WebStorm 2025.1"
        );
        assert_eq!(
            by_path("/Users/alice/Projects/Rover").source,
            "RustRover 2025.10"
        );
        assert!(
            projects
                .iter()
                .all(|project| !project.path.contains("remote"))
        );
    }

    #[test]
    fn diagnostics_distinguish_missing_permission_format_zero_and_query_filtering() {
        let missing = TestHost::default();
        let (projects, missing_diagnostics) =
            scan_projects_with_home_and_diagnostics(&missing, Some("/Users/alice"));
        assert!(projects.is_empty());
        assert_eq!(missing_diagnostics.candidate_files, 0);
        assert!(missing_diagnostics.candidates_missing > 0);
        assert_eq!(missing_diagnostics.permission_denied, 0);

        let denied = TestHost {
            fallback_error: Some(
                "path `~/.local` is outside the plugin's `filesystem_read` roots".to_owned(),
            ),
            ..Default::default()
        };
        let (projects, denied_diagnostics) =
            scan_projects_with_home_and_diagnostics(&denied, Some("/Users/alice"));
        assert!(projects.is_empty());
        assert_eq!(denied_diagnostics.candidate_files, 0);
        assert_eq!(denied_diagnostics.candidates_missing, 0);
        assert!(denied_diagnostics.permission_denied > 0);

        let mut invalid_format = TestHost::default();
        invalid_format.files.insert(
            "~/Library/Application Support/Code/User/globalStorage/storage.json".to_owned(),
            b"{not-json".to_vec(),
        );
        let (projects, format_diagnostics) =
            scan_projects_with_home_and_diagnostics(&invalid_format, Some("/Users/alice"));
        assert!(projects.is_empty());
        assert!(format_diagnostics.unrecognized_format > 0);
        assert_eq!(format_diagnostics.parsed_zero, 0);

        let mut parsed_zero = TestHost::default();
        parsed_zero.files.insert(
            "~/Library/Application Support/Code/User/globalStorage/storage.json".to_owned(),
            br#"{"windowsState":{"openedWindows":[]}}"#.to_vec(),
        );
        let (projects, zero_diagnostics) =
            scan_projects_with_home_and_diagnostics(&parsed_zero, Some("/Users/alice"));
        assert!(projects.is_empty());
        assert!(zero_diagnostics.parsed_zero > 0);
        assert_eq!(zero_diagnostics.unrecognized_format, 0);

        let secret_path = "/Users/alice/Secret Project 123";
        let secret_title = "Secret Project 123";
        let mut filtered = TestHost::default();
        filtered.files.insert(
            "~/Library/Application Support/Code/User/globalStorage/storage.json".to_owned(),
            format!(
                r#"{{"windowsState":{{"lastActiveWindow":{{"folder":"file://{}"}}}}}}"#,
                secret_path.replace(' ', "%20")
            )
            .into_bytes(),
        );
        let (projects, scan_diagnostics) =
            scan_projects_with_home_and_diagnostics(&filtered, Some("/Users/alice"));
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, secret_title);
        assert_eq!(scan_diagnostics.projects, 1);
        let (selected, query_diagnostics) =
            select_projects_with_diagnostics(&projects, "ide-projects", "no-such-project", 10);
        assert!(selected.is_empty());
        assert_eq!(query_diagnostics.scanned_projects, 1);
        assert_eq!(query_diagnostics.selected_projects, 0);
        assert_eq!(query_diagnostics.filtered_out, 1);
        let scan_summary = scan_diagnostics.summary();
        let query_summary = query_diagnostics.summary();
        for summary in [&scan_summary, &query_summary] {
            assert!(!summary.contains("Secret"));
            assert!(!summary.contains("/Users/alice"));
            assert!(summary.len() < 1024, "{summary}");
        }
    }

    #[test]
    fn scan_uses_project_host_home_for_user_home_expansion() {
        let mac_root = "~/Library/Application Support/JetBrains";
        let xml_path = format!("{mac_root}/IntelliJIdea2025.3/options/recentProjects.xml");
        let mut host = TestHost {
            home_override: Some("/Users/host-home".to_owned()),
            ..Default::default()
        };
        host.files.insert(
            xml_path.clone(),
            jetbrains_xml_bytes("$USER_HOME$/Projects/From Host"),
        );
        host.listings.insert(
            mac_root.to_owned(),
            vec![FileEntry {
                path: xml_path,
                is_directory: false,
                size: 128,
                modified_unix_ms: 0,
            }],
        );
        let home = host.home();
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, home.as_deref());
        assert_eq!(projects.len(), 1, "{diagnostics:?}");
        assert_eq!(projects[0].path, "/Users/host-home/Projects/From Host");
    }

    fn jetbrains_xml_bytes(path: &str) -> Vec<u8> {
        format!(
            r#"<application><component name="RecentProjectsManager"><option name="recentPaths"><list><option value="{path}" /></list></option></component></application>"#
        )
        .into_bytes()
    }

    #[test]
    fn vscode_db_shared_history_is_authoritative_and_filters_entries() {
        let dir = TempDir::new("shared-history");
        let value = serde_json::json!({
            "entries": [
                {"folderUri": "file:///Users/alice/Projects/Alpha"},
                {"workspace": {"configPath": "file:///Users/alice/Projects/Demo.code-workspace"}},
                {"fileUri": "file:///Users/alice/Projects/File.txt", "label": "Ignored File"},
                {"remoteAuthority": "ssh-remote+host", "folderUri": "file:///Users/alice/Projects/Remote"},
                {"folderUri": "file:///Users/alice/Projects/Alpha"},
                {"workspace": {"configPath": "file:///Users/alice/Projects/NotWorkspace"}},
                {"folderUri": "vscode-remote://ssh-remote+host/Users/alice/Projects/RemoteUri"},
                {"folderUri": "file:///Users/alice/Projects/Active"},
                {"folderUri": "file:///Users/alice/bad%ZZ"},
                {"folderUri": "file:///Users/alice/%FF"},
                {"folderUri": "relative/path"},
                {"folderUri": "file:///"},
                {"remoteAuthority": "wsl+Ubuntu", "folderUri": "file:///Users/alice/Projects/Wsl"}
            ]
        });
        let shared = recent_db(&dir, "shared.vscdb", &value.to_string());
        let stale = recent_db(
            &dir,
            "global.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/StaleGlobal"}]}"#,
        );
        let host = vscode_storage_host([
            (shared_candidate("vscode"), shared),
            (global_candidate("vscode", 0), stale),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Alpha".to_owned(),
                "/Users/alice/Projects/Demo.code-workspace".to_owned(),
            ]),
            "{vscode:?}"
        );
        assert_eq!(vscode.len(), 3);
        let alpha = vscode
            .iter()
            .find(|project| project.path.ends_with("/Alpha"))
            .unwrap();
        assert_eq!(alpha.recent_order, Some(0));
        assert_eq!(alpha.active_rank, 1);
        assert_eq!(alpha.source, "VS Code");
        let demo = vscode
            .iter()
            .find(|project| project.path.ends_with("/Demo.code-workspace"))
            .unwrap();
        assert_eq!(demo.name, "Demo");
        assert_eq!(demo.recent_order, Some(1));
        let active = vscode
            .iter()
            .find(|project| project.path.ends_with("/Active"))
            .unwrap();
        assert_eq!(active.active_rank, 2);
        assert_eq!(diagnostics.db_ok, 1);
        assert_eq!(diagnostics.db_corrupt, 0);
        assert_eq!(diagnostics.db_invalid, 0);
        assert!(diagnostics.rejected_paths >= 6);
        let resolved = host.resolved_db_candidates();
        assert!(resolved.contains(&shared_candidate("vscode")));
        assert!(!resolved.contains(&global_candidate("vscode", 0)));
        assert!(!resolved.contains(&global_candidate("vscode", 1)));
    }

    #[test]
    fn vscode_db_shared_fallthrough_and_failure_rules() {
        let dir = TempDir::new("fallthrough");

        let no_key_path = dir.path().join("no-key.vscdb");
        let no_key_connection = create_recent_db(&no_key_path);
        no_key_connection
            .execute(
                "INSERT INTO ItemTable (key, value) VALUES ('other.key', 'other')",
                [],
            )
            .unwrap();
        drop(no_key_connection);
        let global = recent_db(
            &dir,
            "global.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/Global"}]}"#,
        );
        let host = vscode_storage_host([
            (
                shared_candidate("vscode"),
                no_key_path.to_string_lossy().into_owned(),
            ),
            (global_candidate("vscode", 0), global),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Global".to_owned(),
            ]),
            "{vscode:?}"
        );
        assert_eq!(diagnostics.db_no_key, 1);
        assert_eq!(diagnostics.db_ok, 1);
        assert!(
            host.resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let stale = recent_db(
            &dir,
            "stale.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/StaleGlobal"}]}"#,
        );
        let empty = recent_db(&dir, "empty.vscdb", r#"{"entries":[]}"#);
        let host = vscode_storage_host([
            (shared_candidate("vscode"), empty),
            (global_candidate("vscode", 0), stale.clone()),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from(["/Users/alice/Projects/Active".to_owned()])
        );
        assert_eq!(diagnostics.db_ok, 1);
        assert!(
            !host
                .resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let corrupt_path = dir.path().join("corrupt.vscdb");
        fs::write(&corrupt_path, b"not a sqlite database").unwrap();
        let host = vscode_storage_host([
            (
                shared_candidate("vscode"),
                corrupt_path.to_string_lossy().into_owned(),
            ),
            (global_candidate("vscode", 0), stale.clone()),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_corrupt, 1);
        assert_eq!(diagnostics.db_ok, 0);
        assert!(
            !host
                .resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let invalid_json = recent_db(&dir, "invalid-json.vscdb", "not-json");
        let host = vscode_storage_host([
            (shared_candidate("vscode"), invalid_json),
            (global_candidate("vscode", 0), stale.clone()),
        ]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_invalid, 1);
        assert!(
            !host
                .resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let mut denied_host = vscode_storage_host([(global_candidate("vscode", 0), stale.clone())]);
        denied_host.db_errors.insert(
            shared_candidate("vscode"),
            "path `~/.vscode-shared` is outside the plugin's `filesystem_read` roots".to_owned(),
        );
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&denied_host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_denied, 1);
        assert!(
            denied_host
                .resolved_db_candidates()
                .contains(&shared_candidate("vscode"))
        );
        assert!(
            !denied_host
                .resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let global_no_key = dir.path().join("global-no-key.vscdb");
        let connection = create_recent_db(&global_no_key);
        connection
            .execute(
                "INSERT INTO ItemTable (key, value) VALUES ('other.key', 'other')",
                [],
            )
            .unwrap();
        drop(connection);
        let host = vscode_storage_host([(
            global_candidate("vscode", 0),
            global_no_key.to_string_lossy().into_owned(),
        )]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert!(diagnostics.db_missing >= 1);
        assert_eq!(diagnostics.db_no_key, 1);
        assert_eq!(diagnostics.db_ok, 0);

        let global_corrupt_path = dir.path().join("global-corrupt.vscdb");
        fs::write(&global_corrupt_path, b"not a sqlite database").unwrap();
        let host = vscode_storage_host([(
            global_candidate("vscode", 0),
            global_corrupt_path.to_string_lossy().into_owned(),
        )]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_corrupt, 1);
        assert_eq!(diagnostics.db_ok, 0);

        let old_host = vscode_storage_host([(
            shared_candidate("vscode"),
            recent_db(
                &dir,
                "old-host.vscdb",
                r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/Database"}]}"#,
            ),
        )]);
        let mut old_host = old_host;
        old_host.path_service = false;
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&old_host, Some("/Users/alice"));
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_ok, 0);
        assert!(old_host.resolved_db_candidates().is_empty());
    }

    #[test]
    fn vscode_db_rejects_bad_schema_values_limits_and_keeps_valid_boundaries() {
        let fallback_paths = BTreeSet::from([
            "/Users/alice/Projects/Active".to_owned(),
            "/Users/alice/Projects/Legacy".to_owned(),
        ]);
        let invalid_cases: Vec<(&str, DbSetup)> = vec![
            (
                "missing-table",
                Box::new(|path| {
                    let connection = Connection::open(path).unwrap();
                    connection
                        .execute_batch("CREATE TABLE OtherTable (key TEXT, value BLOB);")
                        .unwrap();
                }),
            ),
            (
                "missing-column",
                Box::new(|path| {
                    let connection = Connection::open(path).unwrap();
                    connection
                        .execute_batch("CREATE TABLE ItemTable (key TEXT);")
                        .unwrap();
                }),
            ),
            (
                "null",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    connection
                        .execute(
                            "INSERT INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', NULL)",
                            [],
                        )
                        .unwrap();
                }),
            ),
            (
                "integer",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    connection
                        .execute(
                            "INSERT INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', 42)",
                            [],
                        )
                        .unwrap();
                }),
            ),
            (
                "bad-utf8-blob",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    connection
                        .execute(
                            "INSERT INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', ?1)",
                            rusqlite::params![vec![0xff_u8, 0xfe]],
                        )
                        .unwrap();
                }),
            ),
            (
                "oversize",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    write_recent_json(&connection, &" ".repeat(MAX_RECENT_VALUE_BYTES + 1));
                }),
            ),
            (
                "missing-entries",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    write_recent_json(&connection, "{}");
                }),
            ),
            (
                "non-array-entries",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    write_recent_json(&connection, r#"{"entries":{}}"#);
                }),
            ),
            (
                "top-level-array",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    write_recent_json(&connection, "[]");
                }),
            ),
            (
                "invalid-json",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    write_recent_json(&connection, "{bad");
                }),
            ),
            (
                "too-many-entries",
                Box::new(|path| {
                    let connection = create_recent_db(path);
                    let entries =
                        vec![serde_json::json!({"folderUri": "file:///Users/alice/Ignored"}); 501];
                    write_recent_json(
                        &connection,
                        &serde_json::json!({"entries": entries}).to_string(),
                    );
                }),
            ),
        ];
        for (label, setup) in invalid_cases {
            let (projects, diagnostics, host) =
                scan_with_shared_db(&format!("invalid-{label}"), setup);
            let vscode = projects_for(&projects, "vscode");
            assert_eq!(
                project_paths(&vscode),
                fallback_paths,
                "{label}: {diagnostics:?}"
            );
            assert_eq!(diagnostics.db_ok, 0, "{label}");
            assert!(
                diagnostics.db_invalid > 0
                    || diagnostics.db_corrupt > 0
                    || diagnostics.db_oversize > 0,
                "{label}: {diagnostics:?}"
            );
            if label == "oversize" {
                assert_eq!(diagnostics.db_oversize, 1, "{label}");
            }
            assert!(
                !host
                    .resolved_db_candidates()
                    .contains(&global_candidate("vscode", 0)),
                "{label} must not read global"
            );
        }

        let boundary = scan_with_shared_db("max-value", |path| {
            let connection = create_recent_db(path);
            let base = r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/MaxBoundary"}]}"#;
            let value = format!("{base}{}", " ".repeat(MAX_RECENT_VALUE_BYTES - base.len()));
            assert_eq!(value.len(), MAX_RECENT_VALUE_BYTES);
            write_recent_json(&connection, &value);
        });
        let vscode = projects_for(&boundary.0, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/MaxBoundary".to_owned(),
            ])
        );
        assert_eq!(boundary.1.db_ok, 1);
        assert_eq!(boundary.1.db_oversize, 0);

        let exact_500 = scan_with_shared_db("exact-500", |path| {
            let connection = create_recent_db(path);
            let entries = vec![serde_json::json!({}); 500];
            write_recent_json(
                &connection,
                &serde_json::json!({"entries": entries}).to_string(),
            );
        });
        let vscode = projects_for(&exact_500.0, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from(["/Users/alice/Projects/Active".to_owned()])
        );
        assert_eq!(exact_500.1.db_ok, 1);
        assert_eq!(exact_500.1.db_invalid, 0);

        let file_only = scan_with_shared_db("file-only", |path| {
            let connection = create_recent_db(path);
            write_recent_json(
                &connection,
                r#"{"entries":[{"fileUri":"file:///Users/alice/Projects/File.txt","label":"File"},{"unknown":{"folderUri":"file:///Users/alice/Projects/Unknown"}}]}"#,
            );
        });
        let vscode = projects_for(&file_only.0, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from(["/Users/alice/Projects/Active".to_owned()])
        );
        assert_eq!(file_only.1.db_ok, 1);
    }

    #[test]
    fn vscode_db_keeps_400_project_and_50_query_limits() {
        let dir = TempDir::new("limits");
        let entries: Vec<_> = (0..450)
            .map(|index| {
                serde_json::json!({
                    "folderUri": format!("file:///Users/alice/Projects/P{index:03}")
                })
            })
            .collect();
        let shared = recent_db(
            &dir,
            "many.vscdb",
            &serde_json::json!({"entries": entries}).to_string(),
        );
        let host = TestHost::with_db_paths([(shared_candidate("vscode"), shared)]);
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        assert_eq!(projects.len(), MAX_PROJECTS);
        assert_eq!(diagnostics.projects, MAX_PROJECTS);
        assert_eq!(diagnostics.db_ok, 1);
        let selected = select_projects(&projects, "ide-projects", "", 100);
        assert_eq!(selected.len(), 50);
        assert_eq!(selected[0].path, "/Users/alice/Projects/P000");
        assert_eq!(selected[49].path, "/Users/alice/Projects/P049");
    }

    #[test]
    fn vscode_db_failures_are_isolated_from_other_providers_and_jetbrains() {
        let dir = TempDir::new("isolation");
        let corrupt_path = dir.path().join("corrupt.vscdb");
        fs::write(&corrupt_path, b"not a sqlite database").unwrap();
        let insiders = recent_db(
            &dir,
            "insiders.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/Insiders"}]}"#,
        );
        let vscodium_global = recent_db(
            &dir,
            "vscodium.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/VSCodium"}]}"#,
        );
        let xml_path =
            "~/Library/Application Support/JetBrains/IntelliJIdea2025.3/options/recentProjects.xml"
                .to_owned();
        let mut host = vscode_storage_host([
            (
                shared_candidate("vscode"),
                corrupt_path.to_string_lossy().into_owned(),
            ),
            (shared_candidate("vscode-insiders"), insiders),
            (global_candidate("vscodium", 0), vscodium_global),
        ]);
        host.files.insert(
            xml_path.clone(),
            jetbrains_xml_bytes("$USER_HOME$/Projects/JetBrains Project"),
        );
        host.listings.insert(
            "~/Library/Application Support/JetBrains".to_owned(),
            vec![FileEntry {
                path: xml_path,
                is_directory: false,
                size: 128,
                modified_unix_ms: 0,
            }],
        );
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        assert_eq!(
            project_paths(&projects_for(&projects, "vscode")),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(
            project_paths(&projects_for(&projects, "vscode-insiders")),
            BTreeSet::from(["/Users/alice/Projects/Insiders".to_owned()])
        );
        assert_eq!(
            project_paths(&projects_for(&projects, "vscodium")),
            BTreeSet::from(["/Users/alice/Projects/VSCodium".to_owned()])
        );
        assert_eq!(
            project_paths(&projects_for(&projects, "idea")),
            BTreeSet::from(["/Users/alice/Projects/JetBrains Project".to_owned()])
        );
        assert_eq!(diagnostics.db_corrupt, 1);
        assert_eq!(diagnostics.db_ok, 2);
    }

    #[test]
    fn vscode_db_locks_and_total_scan_budget_degrade_without_blocking_search() {
        let dir = TempDir::new("locked");
        let locked_path = dir.path().join("locked.vscdb");
        let writer = create_recent_db(&locked_path);
        write_recent_json(
            &writer,
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/LockedHistory"}]}"#,
        );
        writer.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let stale = recent_db(
            &dir,
            "stale.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/Projects/StaleGlobal"}]}"#,
        );
        let host = vscode_storage_host([
            (
                shared_candidate("vscode"),
                locked_path.to_string_lossy().into_owned(),
            ),
            (global_candidate("vscode", 0), stale),
        ]);
        let started = Instant::now();
        let (projects, diagnostics) =
            scan_projects_with_home_and_diagnostics(&host, Some("/Users/alice"));
        let elapsed = started.elapsed();
        writer.execute_batch("ROLLBACK;").unwrap();
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_locked, 1);
        assert_eq!(diagnostics.db_ok, 0);
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        assert!(
            host.resolved_db_candidates()
                .contains(&shared_candidate("vscode"))
        );
        assert!(
            !host
                .resolved_db_candidates()
                .contains(&global_candidate("vscode", 0))
        );

        let dir = TempDir::new("budget");
        let slow_path = dir.path().join("slow.vscdb");
        let slow = Connection::open(&slow_path).unwrap();
        slow.execute_batch(
            "CREATE VIEW ItemTable AS \
             WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 1000000000) \
             SELECT CASE WHEN x = 1000000000 THEN 'history.recentlyOpenedPathsList' ELSE 'other' END AS key, \
                    x AS value FROM cnt;",
        )
        .unwrap();
        drop(slow);
        let host = vscode_storage_host([(
            shared_candidate("vscode"),
            slow_path.to_string_lossy().into_owned(),
        )]);
        let mut projects = ProjectMap::new();
        let mut diagnostics = ScanDiagnostics::default();
        let budget = DbScanBudget::new(Duration::from_millis(20));
        scan_vscode_with_budget(&host, &mut projects, &mut diagnostics, &budget);
        let projects: Vec<_> = projects.into_values().collect();
        let vscode = projects_for(&projects, "vscode");
        assert_eq!(
            project_paths(&vscode),
            BTreeSet::from([
                "/Users/alice/Projects/Active".to_owned(),
                "/Users/alice/Projects/Legacy".to_owned(),
            ])
        );
        assert_eq!(diagnostics.db_ok, 0);
        assert!(diagnostics.db_budget >= 3, "{diagnostics:?}");
        assert_eq!(host.resolved_db_candidates().len(), 1);
    }

    #[test]
    fn vscode_db_merge_and_order_use_active_rank_recent_order_and_identity() {
        let mut merged = ProjectMap::new();
        let vscode = provider_by_id("vscode").unwrap();
        let insiders = provider_by_id("vscode-insiders").unwrap();
        insert_project(
            &mut merged,
            Project {
                provider: vscode,
                name: "App".to_owned(),
                path: "/Users/alice/App".to_owned(),
                source: "VS Code".to_owned(),
                active_rank: 1,
                recent_order: Some(4),
            },
        );
        insert_project(
            &mut merged,
            Project {
                provider: vscode,
                name: "App".to_owned(),
                path: "/Users/alice/App".to_owned(),
                source: "VS Code".to_owned(),
                active_rank: 1,
                recent_order: Some(1),
            },
        );
        insert_project(
            &mut merged,
            Project {
                provider: vscode,
                name: "App".to_owned(),
                path: "/Users/alice/App".to_owned(),
                source: "VS Code".to_owned(),
                active_rank: 2,
                recent_order: None,
            },
        );
        assert_eq!(merged.len(), 1);
        let existing = merged.values().next().unwrap();
        assert_eq!(existing.active_rank, 2);
        assert_eq!(existing.recent_order, Some(1));

        insert_project(
            &mut merged,
            Project {
                provider: insiders,
                name: "App".to_owned(),
                path: "/Users/alice/App".to_owned(),
                source: "VS Code Insiders".to_owned(),
                active_rank: 1,
                recent_order: Some(0),
            },
        );
        insert_project(&mut merged, project("vscode", "app", "/Users/alice/app"));
        insert_project(&mut merged, project("vscode", "Win", r"D:\Work\App"));
        insert_project(&mut merged, project("vscode", "Win", r"d:\work\app"));
        assert_eq!(merged.len(), 4);

        let mut current = project("vscode", "Current", "/current");
        current.active_rank = 2;
        let mut zeta = project("vscode", "Zeta", "/zeta");
        zeta.recent_order = Some(2);
        let mut alpha = project("vscode", "Alpha", "/alpha");
        alpha.recent_order = Some(1);
        let mut idea = project("idea", "Gamma", "/gamma");
        idea.recent_order = Some(0);
        let delta = project("vscode", "Delta", "/delta");
        let ordered = select_projects(&[zeta, delta, alpha, current, idea], "ide-projects", "", 10);
        let names: Vec<_> = ordered
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Current", "Gamma", "Alpha", "Zeta", "Delta"]);

        let mut left = project("vscode", "Tie", "/tie-a");
        left.recent_order = Some(1);
        let mut right = project("idea", "Tie", "/tie-b");
        right.recent_order = Some(1);
        let tied = select_projects(&[right, left], "ide-projects", "", 10);
        assert_eq!(
            tied.iter()
                .map(|project| project.path.as_str())
                .collect::<Vec<_>>(),
            ["/tie-a", "/tie-b"]
        );

        let many: Vec<_> = (0..60)
            .map(|index| project("vscode", &format!("P{index:02}"), &format!("/p{index:02}")))
            .collect();
        assert_eq!(select_projects(&many, "ide-projects", "", 100).len(), 50);
    }

    #[test]
    fn manifest_filesystem_read_roots_match_scanned_candidates_exactly() {
        let manifest = include_str!("../manifest.pipit");
        let line = manifest
            .lines()
            .find(|line| line.trim_start().starts_with("filesystem_read ="))
            .expect("filesystem_read permission line");
        let entries: Vec<String> = line
            .split_once('=')
            .expect("permission assignment")
            .1
            .split(',')
            .map(|root| root.trim().to_owned())
            .collect();
        let actual: BTreeSet<String> = entries.iter().cloned().collect();
        assert_eq!(entries.len(), 23);
        assert!(entries.len() <= 24);
        assert_eq!(actual.len(), 23, "filesystem_read roots must be unique");

        let mut expected = BTreeSet::new();
        for provider in providers().filter(|provider| provider.is_vscode()) {
            for root in VSCODE_STORAGE_ROOTS {
                for directory in provider.vscode_storage_dirs {
                    expected.insert(format!(
                        "{root}/{directory}/User/globalStorage/storage.json"
                    ));
                }
            }
            for candidate in vscode_database_candidates(provider) {
                expected.insert(candidate);
            }
        }
        for root in JETBRAINS_ROOTS {
            expected.insert((*root).to_owned());
        }
        assert_eq!(expected.len(), 17);
        expected.insert(ZED_WINDOWS_DATABASE.to_owned());
        expected.insert(ZED_MACOS_DATABASE.to_owned());
        for (st4, st3) in [
            (SUBLIME_WINDOWS_ST4, SUBLIME_WINDOWS_ST3),
            (SUBLIME_MACOS_ST4, SUBLIME_MACOS_ST3),
        ] {
            for directory in [st4, st3] {
                expected.insert(format!("{directory}/{SUBLIME_SESSION_RELATIVE}"));
            }
        }
        assert_eq!(expected.len(), 23);
        assert_eq!(actual, expected);
        for entry in &entries {
            assert!(!entry.contains(['*', '?', '[']), "wildcard root: {entry}");
            assert!(!entry.contains("0-preview"));
            assert!(!entry.ends_with("-wal") && !entry.ends_with("-shm"));
            if JETBRAINS_ROOTS.contains(&entry.as_str()) {
                continue;
            }
            assert!(
                entry.ends_with("/storage.json")
                    || entry.ends_with("/state.vscdb")
                    || entry.ends_with("/0-stable/db.sqlite")
                    || entry.ends_with("/Local/Session.sublime_session"),
                "not an exact storage file: {entry}"
            );
            assert!(!entry.contains("workspaceStorage"));
            assert!(!entry.contains("auth.json"));
            assert!(!entry.contains("Backups"));
            assert!(!entry.ends_with('/'));
        }
        for provider in providers().filter(|provider| provider.is_vscode()) {
            let candidates = vscode_database_candidates(provider);
            assert_eq!(candidates.len(), 3, "{}", provider.id);
            assert!(candidates[0].ends_with("/sharedStorage/state.vscdb"));
            assert!(candidates[1].ends_with("/User/globalStorage/state.vscdb"));
            assert!(candidates[2].ends_with("/User/globalStorage/state.vscdb"));
        }
        assert!(!manifest.contains("auth.json"));
        assert!(!manifest.contains("workspaceStorage"));
        assert!(!manifest.contains("globalStorage/*"));
    }

    fn create_zed_database(
        dir: &TempDir,
        name: &str,
        schema: &str,
        rows: &[(i64, &str, &str, Option<i64>, &str)],
    ) -> String {
        let path = dir.path().join(name);
        let connection = Connection::open(&path).expect("create zed database");
        connection.execute_batch(schema).expect("create zed schema");
        for (id, paths, order, remote, timestamp) in rows {
            connection
                .execute(
                    "INSERT INTO workspaces \
                     (workspace_id, paths, paths_order, remote_connection_id, timestamp) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![id, paths, order, remote, timestamp],
                )
                .expect("insert zed row");
        }
        drop(connection);
        path.to_string_lossy().into_owned()
    }

    fn zed_host(path: &str) -> TestHost {
        TestHost::with_db_paths([(
            zed_database_path_for_platform(cfg!(windows)).to_owned(),
            path.to_owned(),
        )])
    }

    const ZED_TEST_SCHEMA: &str = "CREATE TABLE workspaces (\
        workspace_id INTEGER PRIMARY KEY, paths TEXT, paths_order TEXT, \
        remote_connection_id INTEGER, timestamp TEXT);";

    fn current_sublime_pair() -> (&'static str, &'static str, bool) {
        sublime_platform_directories(cfg!(windows))
    }

    fn session_path_for(windows_style: bool, leaf: &str) -> String {
        if windows_style {
            format!("C:/Users/alice/{leaf}")
        } else {
            format!("/Users/alice/{leaf}")
        }
    }

    fn normalized_test_path(windows_style: bool, leaf: &str) -> String {
        if windows_style {
            format!("C:\\Users\\alice\\{leaf}")
        } else {
            format!("/Users/alice/{leaf}")
        }
    }

    fn install_macos_sublime_session(host: &mut TestHost, bytes: &[u8]) -> String {
        install_sublime_session(host, SUBLIME_MACOS_ST4, bytes)
    }

    fn load_macos_sublime_pair(host: &impl ProjectHost) -> LoadedSource {
        load_sublime_pair(host, SUBLIME_MACOS_ST4, SUBLIME_MACOS_ST3, false)
    }

    fn materialize_macos_sublime(host: &impl ProjectHost) -> (Vec<Project>, ScanDiagnostics) {
        let loaded = std::collections::BTreeMap::from([("sublime", load_macos_sublime_pair(host))]);
        materialize_candidates(host, &["sublime"], &loaded)
    }

    fn install_sublime_session(host: &mut TestHost, directory: &str, bytes: &[u8]) -> String {
        let path = format!("{directory}/{SUBLIME_SESSION_RELATIVE}");
        host.metadata
            .insert(directory.to_owned(), EntryMetadata::Directory);
        host.metadata.insert(
            path.clone(),
            EntryMetadata::File {
                len: bytes.len() as u64,
            },
        );
        host.files.insert(path.clone(), bytes.to_vec());
        path
    }

    #[test]
    fn scope_cache_loads_only_selected_sources_and_respects_per_source_ttl() {
        let dir = TempDir::new("scope-cache");
        let zed_db = create_zed_database(
            &dir,
            "zed.sqlite",
            ZED_TEST_SCHEMA,
            &[(1, "/Users/alice/zed-app", "0", None, "2026-01-01 00:00:00")],
        );
        let (st4, _st3, windows_style) = current_sublime_pair();
        let mut host = zed_host(&zed_db);
        host.home_override = Some("/Users/alice".to_owned());
        host.files.insert(
            "~/AppData/Roaming/Code/User/globalStorage/storage.json".to_owned(),
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///Users/alice/vscode-app"}}}"#
                .to_vec(),
        );
        let idea_xml = format!(
            "{}/IntelliJIdea2025.3/options/recentProjects.xml",
            JETBRAINS_ROOTS[0]
        );
        let pycharm_xml = format!(
            "{}/PyCharm2025.1/options/recentProjects.xml",
            JETBRAINS_ROOTS[0]
        );
        host.files.insert(
            idea_xml.clone(),
            jetbrains_xml_bytes("$USER_HOME$/Projects/idea-app"),
        );
        host.files.insert(
            pycharm_xml.clone(),
            jetbrains_xml_bytes("$USER_HOME$/Projects/pycharm-app"),
        );
        for root in JETBRAINS_ROOTS {
            let entries = [&idea_xml, &pycharm_xml]
                .into_iter()
                .filter(|path| path.starts_with(root))
                .map(|path| file_entry(path.as_str()))
                .collect();
            host.listings.insert((*root).to_owned(), entries);
        }
        let sublime_app = session_path_for(windows_style, "sublime-app");
        let session_json = format!(
            r#"{{"folder_history":["{sublime_app}"],"workspaces":{{"recent_workspaces":[]}}}}"#
        );
        let session_path = install_sublime_session(&mut host, st4, session_json.as_bytes());

        let mut cache = ScopeCache::default();
        let base = Instant::now();
        let projects = cache.projects_for_scope(&host, "vscode", base);
        assert_eq!(
            project_paths(projects),
            BTreeSet::from(["/Users/alice/vscode-app".to_owned()])
        );
        assert!(
            projects
                .iter()
                .all(|project| project.provider.id == "vscode")
        );
        assert!(
            !host
                .resolved_db_candidates()
                .contains(&zed_database_path_for_platform(cfg!(windows)).to_owned())
        );
        assert!(host.range_reads.borrow().is_empty());
        let vscode_reads = host.reads.borrow().len();
        assert!(vscode_reads >= 1);
        assert_eq!(cache.diagnostics().zed_ok, 0);
        assert_eq!(cache.diagnostics().sublime_ok, 0);

        let projects = cache.projects_for_scope(&host, "zed", base);
        assert_eq!(
            project_paths(projects),
            BTreeSet::from(["/Users/alice/zed-app".to_owned()])
        );
        assert_eq!(cache.diagnostics().zed_ok, 1);
        assert_eq!(cache.diagnostics().sublime_ok, 0);
        assert!(host.reads.borrow().len() == vscode_reads);
        assert!(host.range_reads.borrow().is_empty());
        let zed_resolutions = host
            .resolved_db_candidates()
            .iter()
            .filter(|path| *path == &zed_database_path_for_platform(cfg!(windows)).to_owned())
            .count();
        assert_eq!(zed_resolutions, 1);

        let before_reads = host.reads.borrow().len();
        let before_resolutions = host.resolved_db_candidates().len();
        let projects = cache.projects_for_scope(&host, "sublime", base);
        assert_eq!(
            project_paths(projects),
            BTreeSet::from([normalized_test_path(windows_style, "sublime-app")])
        );
        assert_eq!(cache.diagnostics().sublime_ok, 1);
        assert!(host.reads.borrow().len() == before_reads);
        assert!(host.resolved_db_candidates().len() == before_resolutions);
        let range_reads = host.range_reads.borrow().clone();
        assert!(!range_reads.is_empty());
        assert!(range_reads.iter().all(|(path, _, _)| path == &session_path));

        let before_reads = host.reads.borrow().len();
        let before_resolutions = host.resolved_db_candidates().len();
        let before_ranges = host.range_reads.borrow().len();
        let projects = cache.projects_for_scope(&host, "idea", base);
        assert_eq!(
            project_paths(projects),
            BTreeSet::from(["/Users/alice/Projects/idea-app".to_owned()])
        );
        let idea_reads: Vec<_> = host
            .reads
            .borrow()
            .iter()
            .skip(before_reads)
            .cloned()
            .collect();
        assert_eq!(idea_reads, vec![idea_xml.clone()]);
        assert!(host.resolved_db_candidates().len() == before_resolutions);
        assert!(host.range_reads.borrow().len() == before_ranges);

        let before_reads = host.reads.borrow().len();
        let before_resolutions = host.resolved_db_candidates().len();
        let projects = cache.projects_for_scope(&host, "jetbrains", base);
        assert_eq!(projects.len(), 2);
        let jetbrains_reads: Vec<_> = host
            .reads
            .borrow()
            .iter()
            .skip(before_reads)
            .cloned()
            .collect();
        assert_eq!(jetbrains_reads, vec![pycharm_xml.clone()]);
        assert!(!jetbrains_reads.contains(&idea_xml));
        assert!(host.resolved_db_candidates().len() == before_resolutions);

        let before_reads = host.reads.borrow().len();
        let before_resolutions = host.resolved_db_candidates().len();
        let before_ranges = host.range_reads.borrow().len();
        let projects = cache.projects_for_scope(&host, "ide-projects", base);
        assert_eq!(projects.len(), 5, "{projects:?}");
        assert!(host.reads.borrow().len() == before_reads);
        assert!(host.resolved_db_candidates().len() == before_resolutions);
        assert!(host.range_reads.borrow().len() == before_ranges);

        // Per-source TTL: vscode loaded at t0 expires at t0+5s while zed
        // loaded at t0+3s stays cached; zed expires independently at t0+8s.
        let mut ttl_host = zed_host(&zed_db);
        ttl_host.files.insert(
            "~/AppData/Roaming/Code/User/globalStorage/storage.json".to_owned(),
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///Users/alice/vscode-app"}}}"#
                .to_vec(),
        );
        let zed_path = zed_database_path_for_platform(cfg!(windows)).to_owned();
        let zed_resolution_count = |host: &TestHost| {
            host.resolved_db_candidates()
                .iter()
                .filter(|path| **path == zed_path)
                .count()
        };
        let mut ttl_cache = ScopeCache::default();
        ttl_cache.projects_for_scope(&ttl_host, "vscode", base);
        let vscode_reads = ttl_host.reads.borrow().len();
        assert_eq!(zed_resolution_count(&ttl_host), 0);
        ttl_cache.projects_for_scope(&ttl_host, "zed", base + Duration::from_secs(3));
        let zed_resolutions = zed_resolution_count(&ttl_host);
        assert_eq!(zed_resolutions, 1);

        ttl_cache.projects_for_scope(&ttl_host, "vscode", base + Duration::from_secs(4));
        assert!(ttl_host.reads.borrow().len() == vscode_reads);
        ttl_cache.projects_for_scope(&ttl_host, "zed", base + Duration::from_secs(4));
        assert_eq!(zed_resolution_count(&ttl_host), zed_resolutions);

        ttl_cache.projects_for_scope(&ttl_host, "vscode", base + Duration::from_secs(5));
        assert!(ttl_host.reads.borrow().len() > vscode_reads);
        assert_eq!(zed_resolution_count(&ttl_host), zed_resolutions);
        ttl_cache.projects_for_scope(&ttl_host, "zed", base + Duration::from_secs(5));
        assert_eq!(
            zed_resolution_count(&ttl_host),
            zed_resolutions,
            "zed was loaded at t0+3s and must still be fresh at t0+5s"
        );
        let refreshed_vscode_reads = ttl_host.reads.borrow().len();
        ttl_cache.projects_for_scope(&ttl_host, "vscode", base + Duration::from_secs(7));
        assert!(ttl_host.reads.borrow().len() == refreshed_vscode_reads);

        ttl_cache.projects_for_scope(&ttl_host, "zed", base + Duration::from_secs(8));
        assert!(zed_resolution_count(&ttl_host) > zed_resolutions);
    }

    #[test]
    fn bad_sources_do_not_pollute_other_sources() {
        let dir = TempDir::new("bad-source");
        let corrupt_zed = dir.path().join("zed-corrupt.sqlite");
        fs::write(&corrupt_zed, b"not a sqlite database").unwrap();
        let corrupt_vscode = dir.path().join("vscode-corrupt.vscdb");
        fs::write(&corrupt_vscode, b"not a sqlite database").unwrap();
        let insiders = recent_db(
            &dir,
            "insiders.vscdb",
            r#"{"entries":[{"folderUri":"file:///Users/alice/insiders-app"}]}"#,
        );
        let (st4, _st3, windows_style) = current_sublime_pair();
        let mut host = zed_host(&corrupt_zed.to_string_lossy());
        host.db_files.insert(
            shared_candidate("vscode"),
            corrupt_vscode.to_string_lossy().into_owned(),
        );
        host.db_files
            .insert(shared_candidate("vscode-insiders"), insiders);
        let sublime_app = session_path_for(windows_style, "sublime-app");
        let session_json = format!(
            r#"{{"folder_history":["{sublime_app}"],"workspaces":{{"recent_workspaces":[]}}}}"#
        );
        install_sublime_session(&mut host, st4, session_json.as_bytes());
        let mut cache = ScopeCache::default();
        let now = Instant::now();
        let projects = cache.projects_for_scope(&host, "ide-projects", now);
        let paths = project_paths(projects);
        assert!(paths.contains("/Users/alice/insiders-app"), "{paths:?}");
        assert!(
            paths.contains(&normalized_test_path(windows_style, "sublime-app")),
            "{paths:?}"
        );
        assert!(!paths.contains("/Users/alice/vscode-app"));
        assert_eq!(cache.diagnostics().zed_corrupt, 1);
        assert_eq!(cache.diagnostics().db_corrupt, 1);
        let resolutions = host.resolved_db_candidates().len();
        cache.projects_for_scope(&host, "zed", now + Duration::from_secs(1));
        assert!(host.resolved_db_candidates().len() == resolutions);
    }

    #[test]
    fn zed_rows_apply_existence_remote_and_multi_root_rules() {
        let dir = TempDir::new("zed-scan");
        let db = create_zed_database(
            &dir,
            "zed.sqlite",
            ZED_TEST_SCHEMA,
            &[
                (
                    9,
                    "/Users/alice/multi\n/Users/alice/newer-missing",
                    "1,0",
                    None,
                    "2026-01-09 00:00:00",
                ),
                (
                    4,
                    "/Users/alice/only-file.txt",
                    "0",
                    None,
                    "2026-01-08 00:00:00",
                ),
                (
                    3,
                    "/Users/alice/one-missing\n/Users/alice/other-dir",
                    "1,0",
                    None,
                    "2026-01-07 00:00:00",
                ),
                (
                    2,
                    "/Users/alice/dir-with-file\n/Users/alice/some-file.txt",
                    "1,0",
                    None,
                    "2026-01-06 00:00:00",
                ),
                (
                    1,
                    "/Users/alice/multi\n/Users/alice/second",
                    "1,0",
                    None,
                    "2026-01-05 00:00:00",
                ),
                (8, "/Users/alice/multi", "0", None, "2026-01-01 00:00:00"),
                (
                    7,
                    "/Users/alice/remote-dir",
                    "0",
                    Some(42),
                    "2026-01-10 00:00:00",
                ),
                (
                    5,
                    "\\\\wsl$\\Ubuntu\\home\n/Users/alice/wsl-other",
                    "0,1",
                    None,
                    "2026-01-11 00:00:00",
                ),
                (
                    6,
                    "\\\\server\\share\\proj",
                    "0",
                    None,
                    "2026-01-12 00:00:00",
                ),
                (
                    10,
                    "/Users/alice/zeta\n/Users/alice/alpha",
                    "not-an-order",
                    None,
                    "2025-12-01 00:00:00",
                ),
            ],
        );
        let mut host = zed_host(&db);
        host.metadata.insert(
            "/Users/alice/one-missing".to_owned(),
            EntryMetadata::Missing,
        );
        host.metadata.insert(
            "/Users/alice/newer-missing".to_owned(),
            EntryMetadata::Missing,
        );
        host.metadata.insert(
            "/Users/alice/some-file.txt".to_owned(),
            EntryMetadata::File { len: 12 },
        );
        host.metadata.insert(
            "/Users/alice/only-file.txt".to_owned(),
            EntryMetadata::File { len: 12 },
        );

        let loaded = load_sources(&host, Some("/Users/alice"), &["zed"]);
        let source = loaded.get("zed").expect("zed loaded");
        assert_eq!(source.diagnostics.zed_ok, 1);
        assert!(source.diagnostics.zed_rejected >= 2);
        let (projects, diagnostics) = materialize_candidates(&host, &["zed"], &loaded);
        assert_eq!(
            project_paths(&projects),
            BTreeSet::from([
                "/Users/alice/multi".to_owned(),
                "/Users/alice/second".to_owned(),
                "/Users/alice/dir-with-file".to_owned(),
                "/Users/alice/alpha".to_owned(),
                "/Users/alice/zeta".to_owned(),
            ]),
            "{projects:?}"
        );
        assert!(
            projects
                .iter()
                .all(|project| project.provider.id == "zed" && project.source == "Zed")
        );
        let multi = projects
            .iter()
            .find(|project| project.path == "/Users/alice/multi")
            .unwrap();
        assert_eq!(multi.recent_order, Some(6));
        assert!(diagnostics.metadata_missing >= 2);
        assert!(diagnostics.projects <= MAX_PROJECTS);
        let summary = diagnostics.summary();
        assert!(!summary.contains("/Users/alice"));
        assert!(!summary.contains("SELECT"));

        let mut old_host = zed_host(&db);
        old_host.path_service = false;
        let old_loaded = load_sources(&old_host, Some("/Users/alice"), &["zed"]);
        let old_source = old_loaded.get("zed").unwrap();
        assert!(old_source.candidates.is_empty());
        assert_eq!(old_source.diagnostics.zed_ok, 0);
        assert_eq!(old_source.diagnostics.zed_missing, 0);
        assert!(old_host.resolved_db_candidates().is_empty());
    }

    #[test]
    fn zed_failures_map_to_stable_diagnostics() {
        let dir = TempDir::new("zed-failures");
        let corrupt = dir.path().join("corrupt.sqlite");
        fs::write(&corrupt, b"not sqlite").unwrap();
        let corrupt_host = zed_host(&corrupt.to_string_lossy());
        let loaded = load_sources(&corrupt_host, Some("/Users/alice"), &["zed"]);
        assert_eq!(loaded["zed"].diagnostics.zed_corrupt, 1);

        let missing_host = zed_host(&dir.path().join("missing.sqlite").to_string_lossy());
        let loaded = load_sources(&missing_host, Some("/Users/alice"), &["zed"]);
        assert_eq!(loaded["zed"].diagnostics.zed_missing, 1);

        let schema = create_zed_database(
            &dir,
            "schema.sqlite",
            "CREATE TABLE workspaces (workspace_id INTEGER PRIMARY KEY);",
            &[],
        );
        let schema_host = zed_host(&schema);
        let loaded = load_sources(&schema_host, Some("/Users/alice"), &["zed"]);
        assert_eq!(loaded["zed"].diagnostics.zed_schema, 1);

        let locked_path = dir.path().join("locked.sqlite");
        let writer = Connection::open(&locked_path).unwrap();
        writer.execute_batch(ZED_TEST_SCHEMA).unwrap();
        writer
            .execute(
                "INSERT INTO workspaces VALUES (1, '/Users/alice/p', '0', NULL, '2026-01-01 00:00:00')",
                [],
            )
            .unwrap();
        writer.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let locked_host = zed_host(&locked_path.to_string_lossy());
        let started = Instant::now();
        let loaded = load_sources(&locked_host, Some("/Users/alice"), &["zed"]);
        let elapsed = started.elapsed();
        assert_eq!(loaded["zed"].diagnostics.zed_locked, 1);
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        writer.execute_batch("ROLLBACK;").unwrap();
        drop(writer);

        let slow_path = dir.path().join("slow.sqlite");
        let slow = Connection::open(&slow_path).unwrap();
        slow.execute_batch(
            "CREATE VIEW workspaces AS \
             WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 1000000000) \
             SELECT 1 AS workspace_id, \
                    CASE WHEN x = 1000000000 THEN '/Users/alice/p' ELSE '/Users/alice/q' END AS paths, \
                    '0' AS paths_order, NULL AS remote_connection_id, \
                    '2026-01-01 00:00:00' AS timestamp FROM cnt;",
        )
        .unwrap();
        drop(slow);
        let slow_host = zed_host(&slow_path.to_string_lossy());
        let started = Instant::now();
        let loaded = load_sources(&slow_host, Some("/Users/alice"), &["zed"]);
        let elapsed = started.elapsed();
        assert_eq!(loaded["zed"].diagnostics.zed_timeout, 1);
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    }

    #[test]
    fn sublime_st4_st3_selection_and_no_fallback_after_st4_selected() {
        let (st4, st3, windows_style) = current_sublime_pair();
        let st4_session = format!("{st4}/{SUBLIME_SESSION_RELATIVE}");
        let st3_session = format!("{st3}/{SUBLIME_SESSION_RELATIVE}");
        let session = |leaf: &str| {
            format!(
                r#"{{"folder_history":["{}"]}}"#,
                session_path_for(windows_style, leaf)
            )
            .into_bytes()
        };
        let expected = |leaf: &str| normalized_test_path(windows_style, leaf);
        let candidate_paths = |source: &LoadedSource| -> BTreeSet<String> {
            source
                .candidates
                .iter()
                .flat_map(|group| group.paths.iter().map(|path| path.path.clone()))
                .collect()
        };

        let mut host = TestHost::default();
        let st4_bytes = session("st4-app");
        let st3_bytes = session("st3-app");
        install_sublime_session(&mut host, st4, &st4_bytes);
        host.metadata
            .insert(st3.to_owned(), EntryMetadata::Directory);
        host.files.insert(st3_session.clone(), st3_bytes.clone());
        host.metadata.insert(
            st3_session.clone(),
            EntryMetadata::File {
                len: st3_bytes.len() as u64,
            },
        );
        let source = load_sublime_source(&host);
        assert_eq!(
            candidate_paths(&source),
            BTreeSet::from([expected("st4-app")])
        );
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path == &st4_session)
        );
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .any(|(path, _, _)| path == &st4_session)
        );

        let mut host = TestHost::default();
        host.metadata.insert(st4.to_owned(), EntryMetadata::Missing);
        let st3_bytes = session("st3-app");
        install_sublime_session(&mut host, st3, &st3_bytes);
        let source = load_sublime_source(&host);
        assert_eq!(
            candidate_paths(&source),
            BTreeSet::from([expected("st3-app")])
        );
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path == &st3_session)
        );

        // ST4 directory exists but its selected session is corrupt: never fall
        // back to the ST3 directory.
        let mut host = TestHost::default();
        install_sublime_session(&mut host, st4, br#"{"folder_history":["#);
        host.metadata
            .insert(st4.to_owned(), EntryMetadata::Directory);
        host.metadata
            .insert(st3.to_owned(), EntryMetadata::Directory);
        host.files.insert(st3_session.clone(), st3_bytes.clone());
        host.metadata.insert(
            st3_session.clone(),
            EntryMetadata::File {
                len: st3_bytes.len() as u64,
            },
        );
        let source = load_sublime_source(&host);
        assert!(source.candidates.is_empty());
        assert!(source.diagnostics.sublime_corrupt > 0 || source.diagnostics.sublime_truncated > 0);
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path == &st4_session)
        );
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path != &st3_session)
        );

        // ST4 directory exists but its session is missing: no ST3 fallback.
        let mut host = TestHost::default();
        host.metadata
            .insert(st4.to_owned(), EntryMetadata::Directory);
        host.metadata
            .insert(st4_session.clone(), EntryMetadata::Missing);
        host.metadata
            .insert(st3.to_owned(), EntryMetadata::Directory);
        host.files.insert(st3_session.clone(), st3_bytes.clone());
        host.metadata.insert(
            st3_session.clone(),
            EntryMetadata::File {
                len: st3_bytes.len() as u64,
            },
        );
        let source = load_sublime_source(&host);
        assert!(source.candidates.is_empty());
        assert_eq!(source.diagnostics.sublime_missing, 1);
        assert!(host.range_reads.borrow().is_empty());

        // Neither directory exists: empty result, no session read.
        let mut host = TestHost::default();
        host.metadata.insert(st4.to_owned(), EntryMetadata::Missing);
        host.metadata.insert(st3.to_owned(), EntryMetadata::Missing);
        let source = load_sublime_source(&host);
        assert!(source.candidates.is_empty());
        assert!(host.range_reads.borrow().is_empty());

        // macOS pair selection is testable independently on Windows.
        let mut host = TestHost::default();
        host.metadata
            .insert(SUBLIME_MACOS_ST4.to_owned(), EntryMetadata::Missing);
        let mac_session = install_sublime_session(
            &mut host,
            SUBLIME_MACOS_ST3,
            br#"{"folder_history":["/Users/alice/mac-app"]}"#,
        );
        let source = load_sublime_pair(&host, SUBLIME_MACOS_ST4, SUBLIME_MACOS_ST3, false);
        assert_eq!(
            candidate_paths(&source),
            BTreeSet::from(["/Users/alice/mac-app".to_owned()])
        );
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path == &mac_session)
        );
    }

    #[test]
    fn sublime_reads_only_head_and_tail_windows_and_never_middle_content() {
        let mut session = Vec::new();
        session.extend_from_slice(
            br#"{"folder_history":["/Users/alice/head-app"],"windows":[{"buffer":""#,
        );
        let secret = "SECRET_MIDDLE_".repeat(100_000);
        assert!(secret.len() > 1_200_000);
        session.extend_from_slice(secret.as_bytes());
        session.extend_from_slice(
            br#""}],"workspaces":{"recent_workspaces":["/Users/alice/tail-app.sublime-project"]}}"#,
        );
        let len = session.len() as u64;
        let mut host = TestHost::default();
        let session_path = install_macos_sublime_session(&mut host, &session);
        host.metadata.insert(
            "/Users/alice/tail-app.sublime-project".to_owned(),
            EntryMetadata::File { len: 64 },
        );
        let (projects, diagnostics) = materialize_macos_sublime(&host);
        assert_eq!(
            project_paths(&projects),
            BTreeSet::from([
                "/Users/alice/head-app".to_owned(),
                "/Users/alice/tail-app.sublime-project".to_owned(),
            ]),
            "{projects:?} {diagnostics:?}"
        );
        let tail_start = len - SUBLIME_TAIL_BYTES;
        let reads = host.range_reads.borrow().clone();
        assert!(!reads.is_empty());
        let mut saw_head = false;
        let mut saw_tail = false;
        for (path, offset, max_bytes) in &reads {
            assert_eq!(path, &session_path);
            assert!(*max_bytes <= SUBLIME_READ_CHUNK);
            let end = offset + u64::from(*max_bytes);
            if *offset == 0 {
                saw_head = true;
                assert!(end <= SUBLIME_HEAD_BYTES);
            } else {
                saw_tail = true;
                assert!(*offset >= tail_start, "middle read at {offset}");
            }
            assert!(end <= SUBLIME_HEAD_BYTES || *offset >= tail_start);
        }
        assert!(saw_head && saw_tail);
        let summary = diagnostics.summary();
        assert!(!summary.contains("SECRET_MIDDLE"));
        assert!(!summary.contains("/Users/alice"));
        assert!(summary.len() < 1024);
        assert!(host.reads.borrow().is_empty());

        // Small files are read once as a merged overlapping window.
        let small = br#"{"folder_history":["/Users/alice/small-head"],"workspaces":{"recent_workspaces":["/Users/alice/small-tail.sublime-project"]}}"#;
        let mut host = TestHost::default();
        let small_path = install_macos_sublime_session(&mut host, small);
        host.metadata.insert(
            "/Users/alice/small-tail.sublime-project".to_owned(),
            EntryMetadata::File { len: 64 },
        );
        let (projects, _) = materialize_macos_sublime(&host);
        assert_eq!(
            project_paths(&projects),
            BTreeSet::from([
                "/Users/alice/small-head".to_owned(),
                "/Users/alice/small-tail.sublime-project".to_owned(),
            ])
        );
        let reads = host.range_reads.borrow().clone();
        assert_eq!(reads.len(), 1);
        assert_eq!(reads[0].0, small_path);
        assert_eq!(reads[0].1, 0);
    }

    #[test]
    fn sublime_handles_bad_format_keys_utf8_escapes_controls_and_privacy() {
        let run = |session: &[u8]| {
            let mut host = TestHost::default();
            install_macos_sublime_session(&mut host, session);
            let (projects, diagnostics) = materialize_macos_sublime(&host);
            (projects, diagnostics, host)
        };

        // A corrupt recent_workspaces array must not suppress a valid
        // folder_history array.
        let (projects, diagnostics, _) = run(
            br#"{"folder_history":["/Users/alice/ok"],"workspaces":{"recent_workspaces":["bad\q"]}}"#,
        );
        assert_eq!(
            project_paths(&projects),
            BTreeSet::from(["/Users/alice/ok".to_owned()])
        );
        assert!(diagnostics.sublime_corrupt >= 1);
        assert!(diagnostics.sublime_rejected == 0);

        let (projects, diagnostics, _) = run(br#"{"other":[]}"#);
        assert!(projects.is_empty());
        assert!(diagnostics.sublime_unsupported >= 1);

        let (projects, diagnostics, _) = run(br#"{"folder_history":["/Users/alice/ok""#);
        assert!(projects.is_empty());
        assert!(diagnostics.sublime_truncated >= 1);

        let (projects, diagnostics, _) = run(b"{\"folder_history\":[\"/Users/alice/\xff\"]}");
        assert!(projects.is_empty());
        assert!(diagnostics.sublime_corrupt >= 1);

        let (projects, diagnostics, _) =
            run(br#"{"folder_history":["/Users/alice/bad\u0007name"]}"#);
        assert!(projects.is_empty());
        assert!(diagnostics.sublime_rejected >= 1);
        assert!(diagnostics.rejected_paths >= 1);

        let (projects, diagnostics, host) = run(
            br#"{"folder_history":["relative/path","file:///Users/alice/app","\\\\server\\share","\\\\wsl$\\Ubuntu\\home","/Users/alice/\uFFFD"],"workspaces":{"recent_workspaces":[]}}"#,
        );
        assert!(projects.is_empty(), "{projects:?}");
        assert!(diagnostics.sublime_rejected >= 5);
        let summary = diagnostics.summary();
        assert!(!summary.contains("relative"));
        assert!(!summary.contains("Ubuntu"));
        assert!(host.reads.borrow().is_empty());
    }

    #[test]
    fn sublime_project_workspace_mapping_never_reads_project_files() {
        let session = br#"{"folder_history":["/Users/alice/folder","/Users/alice/file-entry"],"workspaces":{"recent_workspaces":["/Users/alice/direct.sublime-project","/Users/alice/derived.sublime-workspace","/Users/alice/missing.sublime-workspace","/Users/alice/readme.txt"]}}"#;
        let mut host = TestHost::default();
        let session_path = install_macos_sublime_session(&mut host, session);
        host.metadata.insert(
            "/Users/alice/direct.sublime-project".to_owned(),
            EntryMetadata::File { len: 64 },
        );
        host.metadata.insert(
            "/Users/alice/derived.sublime-project".to_owned(),
            EntryMetadata::File { len: 64 },
        );
        host.metadata.insert(
            "/Users/alice/missing.sublime-project".to_owned(),
            EntryMetadata::Missing,
        );
        host.metadata.insert(
            "/Users/alice/file-entry".to_owned(),
            EntryMetadata::File { len: 12 },
        );
        // Even if project/workspace contents are present in the fake host,
        // they must never be opened by the plugin.
        host.files.insert(
            "/Users/alice/direct.sublime-project".to_owned(),
            b"SECRET_PROJECT_CONTENT".to_vec(),
        );
        host.files.insert(
            "/Users/alice/derived.sublime-workspace".to_owned(),
            b"SECRET_WORKSPACE_CONTENT".to_vec(),
        );
        let (projects, diagnostics) = materialize_macos_sublime(&host);
        assert_eq!(
            project_paths(&projects),
            BTreeSet::from([
                "/Users/alice/folder".to_owned(),
                "/Users/alice/direct.sublime-project".to_owned(),
                "/Users/alice/derived.sublime-project".to_owned(),
            ]),
            "{projects:?} {diagnostics:?}"
        );
        let direct = projects
            .iter()
            .find(|project| project.path == "/Users/alice/direct.sublime-project")
            .unwrap();
        assert_eq!(direct.name, "direct");
        assert!(direct.source.contains("Sublime Text"));
        assert!(host.reads.borrow().is_empty());
        assert!(
            host.range_reads
                .borrow()
                .iter()
                .all(|(path, _, _)| path == &session_path)
        );
        let summary = diagnostics.summary();
        assert!(!summary.contains("SECRET_PROJECT_CONTENT"));
        assert!(!summary.contains("SECRET_WORKSPACE_CONTENT"));
        assert!(diagnostics.metadata_kind >= 1);
        assert!(diagnostics.metadata_missing >= 1);
        assert_eq!(diagnostics.sublime_rejected, 0);
    }

    #[test]
    fn sublime_limits_each_list_to_five_hundred_and_orders_recent_first() {
        let recent: Vec<String> = (0..=SUBLIME_MAX_ENTRIES)
            .map(|index| format!("\"/Users/alice/p{index:03}.sublime-project\""))
            .collect();
        let folders: Vec<String> = (0..=SUBLIME_MAX_ENTRIES)
            .map(|index| format!("\"/Users/alice/d{index:03}\""))
            .collect();
        let session = format!(
            r#"{{"folder_history":[{}],"workspaces":{{"recent_workspaces":[{}]}}}}"#,
            folders.join(","),
            recent.join(",")
        );
        let mut host = TestHost::default();
        install_macos_sublime_session(&mut host, session.as_bytes());
        let source = load_macos_sublime_pair(&host);
        assert_eq!(source.candidates.len(), 1000);
        assert_eq!(source.diagnostics.sublime_rejected, 0);
        for (index, group) in source.candidates[..500].iter().enumerate() {
            assert!(
                group.paths[0]
                    .path
                    .ends_with(&format!("p{index:03}.sublime-project"))
            );
            assert_eq!(group.paths[0].kind, ProjectEntryKind::SublimeProject);
            assert_eq!(group.recent_order, Some(index as u16));
        }
        for (index, group) in source.candidates[500..].iter().enumerate() {
            assert!(group.paths[0].path.ends_with(&format!("d{index:03}")));
            assert_eq!(group.paths[0].kind, ProjectEntryKind::Directory);
            assert_eq!(
                group.recent_order,
                Some((SUBLIME_MAX_ENTRIES + index) as u16)
            );
        }
    }

    #[test]
    fn sublime_normalizes_windows_and_posix_session_paths() {
        assert_eq!(
            normalize_sublime_session_path("C:/work/app", true).as_deref(),
            Some("C:\\work\\app")
        );
        assert_eq!(
            normalize_sublime_session_path("C:\\work\\app", true).as_deref(),
            Some("C:\\work\\app")
        );
        assert_eq!(
            normalize_sublime_session_path("/C/work/app", true).as_deref(),
            Some("C:\\work\\app")
        );
        assert_eq!(
            normalize_sublime_session_path("/d/work/app", true).as_deref(),
            Some("d:\\work\\app")
        );
        for invalid in [
            "",
            "relative/path",
            "C:relative",
            "\\\\server\\share\\app",
            "//server/share/app",
            "\\\\wsl$\\Ubuntu\\home",
            "file:///C:/work/app",
            "/Users/alice/app",
            "C:/work/bad\u{0007}",
            "C:/work/bad\u{FFFD}",
            "C:/work/../escape",
        ] {
            assert_eq!(
                normalize_sublime_session_path(invalid, true),
                None,
                "{invalid}"
            );
        }
        let too_long = format!("/{}", "a".repeat(1024));
        assert!(normalize_sublime_session_path(&too_long, true).is_none());
        assert!(normalize_sublime_session_path(&too_long, false).is_none());

        assert_eq!(
            normalize_sublime_session_path("/Users/alice/My App", false).as_deref(),
            Some("/Users/alice/My App")
        );
        for invalid in [
            "relative/path",
            "C:/work/app",
            "//server/share",
            "file:///Users/alice/app",
            "/Users/alice/../escape",
            "/Users/alice/bad\u{0007}",
            "/Users/alice/\u{FFFD}",
        ] {
            assert_eq!(
                normalize_sublime_session_path(invalid, false),
                None,
                "{invalid}"
            );
        }
    }

    #[test]
    fn existence_checks_are_bounded_to_500_probes_and_400_projects() {
        let entries = |count: usize| {
            (0..count)
                .map(|index| format!(r#"{{"folderUri":"file:///Users/alice/P{index:03}"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        };
        let storage_path = "~/AppData/Roaming/Code/User/globalStorage/storage.json";

        // First 200 candidates are missing; after 500 probes only 300 of the
        // remaining existing candidates can be kept.
        let mut host = TestHost {
            home_override: Some("/Users/alice".to_owned()),
            ..TestHost::default()
        };
        host.files.insert(
            storage_path.to_owned(),
            format!(r#"{{"openedPathsList":{{"entries":[{}]}}}}"#, entries(700)).into_bytes(),
        );
        for index in 0..200 {
            host.metadata
                .insert(format!("/Users/alice/P{index:03}"), EntryMetadata::Missing);
        }
        let loaded = load_sources(&host, Some("/Users/alice"), &["vscode"]);
        let (projects, diagnostics) = materialize_candidates(&host, &["vscode"], &loaded);
        assert_eq!(diagnostics.metadata_checks, MAX_CANDIDATE_CHECKS);
        assert_eq!(diagnostics.metadata_limited, 1);
        assert_eq!(diagnostics.metadata_missing, 200);
        assert_eq!(projects.len(), 300, "{diagnostics:?}");
        assert!(
            projects
                .iter()
                .all(|project| project.path != "/Users/alice/P000")
        );
        assert!(
            projects
                .iter()
                .any(|project| project.path == "/Users/alice/P200")
        );
        assert!(
            projects
                .iter()
                .any(|project| project.path == "/Users/alice/P499")
        );
        assert!(
            projects
                .iter()
                .all(|project| project.path != "/Users/alice/P500")
        );
        assert!(*host.metadata_calls.borrow() <= MAX_CANDIDATE_CHECKS);

        // All existing: at most 400 projects and never more than 500 probes.
        let mut host = TestHost {
            home_override: Some("/Users/alice".to_owned()),
            ..TestHost::default()
        };
        host.files.insert(
            storage_path.to_owned(),
            format!(r#"{{"openedPathsList":{{"entries":[{}]}}}}"#, entries(600)).into_bytes(),
        );
        let loaded = load_sources(&host, Some("/Users/alice"), &["vscode"]);
        let (projects, diagnostics) = materialize_candidates(&host, &["vscode"], &loaded);
        assert_eq!(projects.len(), MAX_PROJECTS);
        assert!(diagnostics.metadata_checks <= MAX_CANDIDATE_CHECKS);
        assert_eq!(diagnostics.metadata_checks, 400);

        // Present entries with the wrong kind are rejected without reading.
        let mut host = TestHost {
            home_override: Some("/Users/alice".to_owned()),
            ..TestHost::default()
        };
        host.files.insert(
            storage_path.to_owned(),
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///Users/alice/folder"}},"openedPathsList":{"entries":[{"workspace":{"configPath":"file:///Users/alice/not-a-file.code-workspace"}},{"folderUri":"file:///Users/alice/a-file"}]}}"#.to_vec(),
        );
        host.metadata.insert(
            "/Users/alice/folder".to_owned(),
            EntryMetadata::File { len: 1 },
        );
        host.metadata.insert(
            "/Users/alice/a-file".to_owned(),
            EntryMetadata::File { len: 1 },
        );
        host.metadata.insert(
            "/Users/alice/not-a-file.code-workspace".to_owned(),
            EntryMetadata::Directory,
        );
        let loaded = load_sources(&host, Some("/Users/alice"), &["vscode"]);
        let (projects, diagnostics) = materialize_candidates(&host, &["vscode"], &loaded);
        assert!(projects.is_empty(), "{projects:?}");
        assert_eq!(diagnostics.metadata_kind, 3);
        assert!(*host.metadata_calls.borrow() <= 3);
    }

    #[test]
    fn select_projects_filters_zed_and_sublime_scopes_and_diagnostics_stay_bounded() {
        let projects = vec![
            project("vscode", "shared", "/work/shared"),
            project("zed", "shared", "/work/shared"),
            project("sublime", "shared", "/work/shared"),
            project("idea", "shared", "/work/shared"),
        ];
        assert_eq!(select_projects(&projects, "ide-projects", "", 20).len(), 4);
        let zed = select_projects(&projects, "zed", "", 20);
        assert_eq!(zed.len(), 1);
        assert_eq!(zed[0].provider.id, "zed");
        let sublime = select_projects(&projects, "sublime", "", 20);
        assert_eq!(sublime.len(), 1);
        assert_eq!(sublime[0].provider.id, "sublime");
        let vscode = select_projects(&projects, "vscode", "", 20);
        assert_eq!(vscode.len(), 1);
        assert_eq!(vscode[0].provider.id, "vscode");

        let diagnostics = ScanDiagnostics {
            projects: 400,
            metadata_checks: 500,
            zed_corrupt: 2,
            zed_locked: 1,
            zed_timeout: 1,
            zed_schema: 1,
            sublime_truncated: 1,
            sublime_corrupt: 2,
            ..ScanDiagnostics::default()
        };
        let summary = diagnostics.summary();
        for key in [
            "metadata_checks=500",
            "zed_corrupt=2",
            "zed_locked=1",
            "zed_timeout=1",
            "zed_schema=1",
            "sublime_truncated=1",
            "sublime_corrupt=2",
        ] {
            assert!(summary.contains(key), "missing `{key}` in {summary}");
        }
        assert!(summary.len() < 1024, "{}", summary.len());
        assert!(!summary.contains('/'));
    }
}
