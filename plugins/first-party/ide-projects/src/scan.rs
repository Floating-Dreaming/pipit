//! On-demand project discovery from IDE-owned recent-project state.

use std::cmp::Ordering;

use crate::ProjectHost;
use crate::providers::{
    IdeProvider, JetBrainsConfigPrefix, compare_jetbrains_versions, jetbrains_config_match,
    providers,
};

pub(crate) const MAX_PROJECTS: usize = 400;
const MAX_PATH_BYTES: usize = 1024;
const MAX_JETBRAINS_XML_FILES: usize = 32;
const MAX_JETBRAINS_XML_TOTAL_BYTES: usize = 2 * 1024 * 1024;

const VSCODE_STORAGE_ROOTS: &[&str] = &["~/AppData/Roaming", "~/Library/Application Support"];

const JETBRAINS_ROOTS: &[&str] = &[
    "~/AppData/Roaming/JetBrains",
    "~/Library/Application Support/JetBrains",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Project {
    pub provider: &'static IdeProvider,
    pub name: String,
    pub path: String,
    pub source: String,
    pub active_rank: u8,
}

pub(crate) type ProjectMap = std::collections::BTreeMap<(&'static str, String), Project>;

pub(crate) fn scan_projects(host: &impl ProjectHost) -> Vec<Project> {
    scan_projects_with_home(host, home_dir().as_deref())
}

pub(crate) fn scan_projects_with_home(host: &impl ProjectHost, home: Option<&str>) -> Vec<Project> {
    let mut projects = ProjectMap::new();
    scan_vscode(host, &mut projects);
    scan_jetbrains(host, home, &mut projects);
    let mut projects: Vec<_> = projects.into_values().collect();
    projects.sort_by(project_order);
    projects.truncate(MAX_PROJECTS);
    projects
}

fn scan_vscode(host: &impl ProjectHost, projects: &mut ProjectMap) {
    for provider in providers().filter(|provider| provider.is_vscode()) {
        for root in VSCODE_STORAGE_ROOTS {
            for directory in provider.vscode_storage_dirs {
                let path = format!("{root}/{directory}/User/globalStorage/storage.json");
                let Ok(bytes) = host.read_file(&path) else {
                    continue;
                };
                parse_vscode_storage(&bytes, provider, projects);
            }
        }
    }
}

fn scan_jetbrains(host: &impl ProjectHost, home: Option<&str>, projects: &mut ProjectMap) {
    let mut candidates = Vec::new();
    for root in JETBRAINS_ROOTS {
        let Ok(entries) = host.list_files(root) else {
            continue;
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

    let mut accepted_versions: Vec<AcceptedJetBrainsVersion> = Vec::new();
    let mut bytes_budget = MAX_JETBRAINS_XML_TOTAL_BYTES;
    for candidate in plan_jetbrains_scans(candidates) {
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
        let Ok(bytes) = host.read_file(&candidate.path) else {
            continue;
        };
        if bytes.len() > bytes_budget {
            continue;
        }
        bytes_budget -= bytes.len();
        if !parse_jetbrains_xml(
            &bytes,
            home,
            candidate.provider,
            &candidate.source,
            projects,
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
fn plan_jetbrains_scans(candidates: Vec<JetBrainsCandidate>) -> Vec<JetBrainsCandidate> {
    let jetbrains_providers: Vec<_> = providers()
        .filter(|provider| provider.is_jetbrains())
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

fn parse_vscode_storage(bytes: &[u8], provider: &'static IdeProvider, projects: &mut ProjectMap) {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return;
    };

    if let Some(window) = value.pointer("/windowsState/lastActiveWindow") {
        collect_vscode_window(window, provider, 2, projects);
    }
    if let Some(windows) = value
        .pointer("/windowsState/openedWindows")
        .and_then(serde_json::Value::as_array)
    {
        for window in windows {
            collect_vscode_window(window, provider, 1, projects);
        }
    }
    if let Some(workspaces) = value
        .pointer("/profileAssociations/workspaces")
        .and_then(serde_json::Value::as_object)
    {
        for uri in workspaces.keys() {
            insert_vscode_uri(uri, provider, 1, projects);
        }
    }
    if let Some(backups) = value.pointer("/backupWorkspaces/workspaces") {
        collect_vscode_collection(backups, provider, projects);
    }
}

fn collect_vscode_collection(
    value: &serde_json::Value,
    provider: &'static IdeProvider,
    projects: &mut ProjectMap,
) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_vscode_window(item, provider, 1, projects);
            }
        }
        serde_json::Value::Object(items) => {
            for (key, item) in items {
                insert_vscode_uri(key, provider, 1, projects);
                collect_vscode_window(item, provider, 1, projects);
            }
        }
        _ => {}
    }
}

fn collect_vscode_window(
    window: &serde_json::Value,
    provider: &'static IdeProvider,
    active_rank: u8,
    projects: &mut ProjectMap,
) {
    if let Some(folder) = window.get("folder").and_then(serde_json::Value::as_str) {
        insert_vscode_uri(folder, provider, active_rank, projects);
    }
    if let Some(config_path) = window
        .pointer("/workspaceIdentifier/configPath")
        .and_then(serde_json::Value::as_str)
    {
        insert_vscode_uri(config_path, provider, active_rank, projects);
    }
    if let Some(config_path) = window.get("configPath").and_then(serde_json::Value::as_str) {
        insert_vscode_uri(config_path, provider, active_rank, projects);
    }
}

fn insert_vscode_uri(
    uri: &str,
    provider: &'static IdeProvider,
    active_rank: u8,
    projects: &mut ProjectMap,
) {
    let Some(path) = file_uri_to_path(uri).and_then(|path| validate_project_path(&path)) else {
        return;
    };
    insert_project(
        projects,
        Project {
            provider,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: provider.label.to_owned(),
            active_rank,
        },
    );
}

fn parse_jetbrains_xml(
    bytes: &[u8],
    home: Option<&str>,
    provider: &'static IdeProvider,
    source: &str,
    projects: &mut ProjectMap,
) -> bool {
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Some(component) = component_body(xml, "RecentProjectsManager") else {
        return false;
    };

    let mut paths = Vec::new();
    collect_tag_attributes(component, "<entry", "key", &mut paths, 128);
    for value in collection_option_values(component, "recentPaths") {
        paths.push(value);
    }

    let mut inserted = false;
    for raw_path in paths {
        let Some(path) =
            expand_jetbrains_path(&raw_path, home).and_then(|path| validate_project_path(&path))
        else {
            continue;
        };
        inserted |= insert_project(
            projects,
            Project {
                provider,
                name: project_name(&path).unwrap_or_else(|| path.clone()),
                path,
                source: source.to_owned(),
                active_rank: 1,
            },
        );
    }
    inserted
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
    if uri.len() < 7 || !uri[..7].eq_ignore_ascii_case("file://") {
        return None;
    }
    let raw = uri[7..].split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(raw)?;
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
    let mut normalized = path.trim().to_owned();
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

fn looks_like_windows_path(path: &str) -> bool {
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

fn join_home_path(home: &str, rest: &str) -> Option<String> {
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

fn home_dir() -> Option<String> {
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
    } else {
        leaf
    };
    (!name.is_empty()).then(|| name.to_owned())
}

fn insert_project(projects: &mut ProjectMap, project: Project) -> bool {
    if project.name.is_empty() || project.path.is_empty() {
        return false;
    }
    let key = (project.provider.id, project.path.to_lowercase());
    match projects.get_mut(&key) {
        Some(existing) => {
            if project.active_rank > existing.active_rank {
                existing.active_rank = project.active_rank;
                existing.source = project.source;
            }
            false
        }
        None => {
            projects.insert(key, project);
            true
        }
    }
}

fn project_order(left: &Project, right: &Project) -> Ordering {
    right
        .active_rank
        .cmp(&left.active_rank)
        .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
        .then_with(|| left.provider.id.cmp(right.provider.id))
}

pub(crate) fn select_projects(
    projects: &[Project],
    scope_id: &str,
    query: &str,
    limit: u16,
) -> Vec<Project> {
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
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, project)| project.clone())
        .collect()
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
    use super::*;
    use crate::providers::provider_by_id;

    fn project(provider: &str, name: &str, path: &str) -> Project {
        let provider = provider_by_id(provider).expect("known provider");
        Project {
            provider,
            name: name.to_owned(),
            path: path.to_owned(),
            source: provider.label.to_owned(),
            active_rank: 1,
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
}
