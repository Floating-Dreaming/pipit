//! JetBrains recent-project XML discovery.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::ProjectHost;
use crate::providers::{
    IdeProvider, JetBrainsConfigPrefix, compare_jetbrains_versions, jetbrains_config_match,
    providers,
};

use super::diagnostics::ScanDiagnostics;
use super::paths::{
    file_uri_to_path, join_home_path, normalize_path, project_name, validate_local_project_path,
};
use super::{LoadedSource, Project, ProjectMap, insert_project, projects_to_candidates};

pub(super) const MAX_JETBRAINS_XML_FILES: usize = 32;
pub(super) const MAX_JETBRAINS_XML_TOTAL_BYTES: usize = 2 * 1024 * 1024;
pub(super) const JETBRAINS_ROOTS: &[&str] = &[
    "~/AppData/Roaming/JetBrains",
    "~/Library/Application Support/JetBrains",
];

pub(super) fn collect_jetbrains_candidates(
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

pub(super) fn load_jetbrains_sources(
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
pub(super) struct JetBrainsCandidate {
    pub(super) path: String,
    pub(super) provider: &'static IdeProvider,
    pub(super) config_prefix: &'static str,
    pub(super) source: String,
    pub(super) version: String,
    pub(super) file_rank: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AcceptedJetBrainsVersion {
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
pub(super) fn plan_jetbrains_scans(candidates: Vec<JetBrainsCandidate>) -> Vec<JetBrainsCandidate> {
    let all_ids: Vec<&'static str> = providers()
        .filter(|provider| provider.is_jetbrains())
        .map(|provider| provider.id)
        .collect();
    plan_jetbrains_scans_for(candidates, &all_ids)
}

pub(super) fn plan_jetbrains_scans_for(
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

pub(super) fn jetbrains_candidate_order(
    left: &JetBrainsCandidate,
    right: &JetBrainsCandidate,
) -> Ordering {
    compare_jetbrains_versions(&right.version, &left.version)
        .then_with(|| left.file_rank.cmp(&right.file_rank))
        .then_with(|| left.path.cmp(&right.path))
}

pub(super) fn jetbrains_file_rank(path: &str) -> Option<u8> {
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

pub(super) fn jetbrains_config_for_path(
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

#[cfg(test)]
pub(super) fn parse_jetbrains_xml(
    bytes: &[u8],
    home: Option<&str>,
    provider: &'static IdeProvider,
    source: &str,
    projects: &mut ProjectMap,
) -> bool {
    let mut diagnostics = ScanDiagnostics::default();
    parse_jetbrains_xml_with_diagnostics(bytes, home, provider, source, projects, &mut diagnostics)
}

pub(super) fn parse_jetbrains_xml_with_diagnostics(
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

pub(super) fn recent_projects_component_body(xml: &str) -> Option<&str> {
    [
        "RecentProjectsManager",
        "RecentDirectoryProjectsManager",
        "RecentProjectDirectoriesManager",
    ]
    .into_iter()
    .find_map(|name| component_body(xml, name))
}

pub(super) fn component_body<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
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

pub(super) fn collect_tag_attributes(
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

pub(super) fn collection_option_values(body: &str, option_name: &str) -> Vec<String> {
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

pub(super) fn xml_attr(tag: &str, attribute: &str) -> Option<String> {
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

pub(super) fn decode_xml_entities(value: &str) -> String {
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

pub(super) fn expand_jetbrains_path(raw: &str, home: Option<&str>) -> Option<String> {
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
