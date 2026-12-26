//! On-demand project discovery from IDE-owned recent-project state.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::providers::{IdeProvider, providers};
use crate::{EntryMetadata, ProjectHost};

mod diagnostics;
mod jetbrains;
mod paths;
mod selection;
mod sublime;
mod vscode;
mod zed;

#[cfg(test)]
mod tests;

use diagnostics::ScanDiagnostics;
use jetbrains::load_jetbrains_sources;
use paths::project_identity_path;
use sublime::load_sublime_source;
use vscode::{DbScanBudget, VSCODE_DB_SCAN_BUDGET, scan_vscode_provider};
use zed::load_zed_source;

pub(crate) use diagnostics::QueryDiagnostics;
pub(crate) use paths::{
    join_home_path, local_home_dir, looks_like_windows_path, project_name, validate_project_path,
};
#[cfg(test)]
pub(crate) use selection::select_projects;
pub(crate) use selection::select_projects_with_diagnostics;

pub(crate) const MAX_PROJECTS: usize = 400;
pub(crate) const MAX_CANDIDATE_CHECKS: usize = 500;
pub(crate) const SCAN_TTL: Duration = Duration::from_secs(5);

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
