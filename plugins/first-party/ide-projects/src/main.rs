use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest,
    host::{self, FileEntry, WindowInfo},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCAN_TTL: Duration = Duration::from_secs(5);
const MAX_CONFIG_BYTES: u32 = 256 * 1024;
const MAX_PROJECTS: usize = 400;
const MAX_WINDOWS: u16 = 300;
const MAX_PATH_BYTES: usize = 1024;
const MAX_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;
const JETBRAINS_ROOTS: &[&str] = &[
    "~/AppData/Roaming/JetBrains",
    "~/Library/Application Support/JetBrains",
];

const VSCODE_STORAGE_SOURCES: &[(&str, &str)] = &[
    (
        "~/AppData/Roaming/Code/User/globalStorage/storage.json",
        "VS Code",
    ),
    (
        "~/AppData/Roaming/Code - Insiders/User/globalStorage/storage.json",
        "VS Code Insiders",
    ),
    (
        "~/AppData/Roaming/VSCodium/User/globalStorage/storage.json",
        "VSCodium",
    ),
    (
        "~/Library/Application Support/Code/User/globalStorage/storage.json",
        "VS Code",
    ),
    (
        "~/Library/Application Support/Code - Insiders/User/globalStorage/storage.json",
        "VS Code Insiders",
    ),
    (
        "~/Library/Application Support/VSCodium/User/globalStorage/storage.json",
        "VSCodium",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Ide {
    VSCode,
    IntelliJ,
}

impl Ide {
    fn id(self) -> &'static str {
        match self {
            Self::VSCode => "vscode",
            Self::IntelliJ => "idea",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::VSCode => "VS Code",
            Self::IntelliJ => "IntelliJ IDEA",
        }
    }

    fn from_id(value: &str) -> Option<Self> {
        match value {
            "vscode" => Some(Self::VSCode),
            "idea" => Some(Self::IntelliJ),
            _ => None,
        }
    }

    fn program_setting(self) -> &'static str {
        match self {
            Self::VSCode => "vscode_program",
            Self::IntelliJ => "idea_program",
        }
    }

    fn default_program(self) -> &'static str {
        match self {
            Self::VSCode => "code",
            Self::IntelliJ => "idea",
        }
    }

    fn allowed_program(self, value: &str) -> Option<&'static str> {
        match (self, value) {
            (Self::VSCode, "code") => Some("code"),
            (Self::VSCode, "code-insiders") => Some("code-insiders"),
            (Self::VSCode, "codium") => Some("codium"),
            (Self::IntelliJ, "idea") => Some("idea"),
            (Self::IntelliJ, "idea64") => Some("idea64"),
            _ => None,
        }
    }

    fn scope_matches(self, scope_id: &str) -> bool {
        match scope_id {
            "vscode" => self == Self::VSCode,
            "idea" => self == Self::IntelliJ,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Project {
    ide: Ide,
    name: String,
    path: String,
    source: String,
    active_rank: u8,
}

#[derive(Debug, Serialize, Deserialize)]
struct ProjectReference {
    ide: String,
    path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LaunchPlan {
    program: String,
    args: Vec<String>,
}

#[derive(Default)]
struct ProjectCache {
    projects: Vec<Project>,
    loaded_at: Option<Instant>,
}

#[derive(Default)]
struct IdeProjectsPlugin {
    cache: ProjectCache,
}

impl IdeProjectsPlugin {
    fn projects(&mut self, host: &impl ProjectHost) -> &[Project] {
        let stale = self
            .cache
            .loaded_at
            .is_none_or(|loaded_at| loaded_at.elapsed() >= SCAN_TTL);
        if stale {
            self.cache.projects = scan_projects(host);
            self.cache.loaded_at = Some(Instant::now());
        }
        &self.cache.projects
    }
}

impl PipitPlugin for IdeProjectsPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let projects = self.projects(&NativeProjectHost);
        select_projects(projects, &req.scope_id, &req.query, req.limit)
            .into_iter()
            .filter_map(query_item)
            .collect()
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let reference: ProjectReference = match serde_json::from_str(&req.argument) {
            Ok(reference) => reference,
            Err(error) => return failure(format!("项目参数无效：{error}")),
        };
        let Some(ide) = Ide::from_id(&reference.ide) else {
            return failure("未知的 IDE 类型".to_owned());
        };
        let Some(path) = validate_project_path(&reference.path) else {
            return failure("项目路径无效或不受支持".to_owned());
        };
        let project = Project {
            ide,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: ide.label().to_owned(),
            active_rank: 0,
        };
        match open_project(&project, &NativeProjectHost) {
            Ok(status) => ActionResponse {
                status,
                ..ActionResponse::default()
            },
            Err(error) => failure(error),
        }
    }
}

trait ProjectHost {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, String>;
    fn list_files(&self, path: &str) -> Result<Vec<FileEntry>, String>;
    fn list_windows(&self) -> Result<Vec<WindowInfo>, String>;
    fn control_window(&self, hwnd: i64, expected_title: &str) -> Result<(), String>;
    fn spawn_process(&self, program: &str, args: &[String]) -> Result<(), String>;
    fn setting(&self, key: &str) -> Option<String>;
}

struct NativeProjectHost;

impl ProjectHost for NativeProjectHost {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
        host::read_file(path, 0, MAX_CONFIG_BYTES)
    }

    fn list_files(&self, path: &str) -> Result<Vec<FileEntry>, String> {
        host::list_files(path, 3, 1000)
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        host::list_windows(MAX_WINDOWS)
    }

    fn control_window(&self, hwnd: i64, expected_title: &str) -> Result<(), String> {
        host::control_window(hwnd, expected_title, host::WindowAction::Focus)
    }

    fn spawn_process(&self, program: &str, args: &[String]) -> Result<(), String> {
        host::spawn_process(program, args, None, false)
    }

    fn setting(&self, key: &str) -> Option<String> {
        host::get_setting(key).ok().flatten()
    }
}

type ProjectMap = BTreeMap<(u8, String), Project>;

fn scan_projects(host: &impl ProjectHost) -> Vec<Project> {
    let mut projects = ProjectMap::new();
    for &(path, label) in VSCODE_STORAGE_SOURCES {
        let Ok(bytes) = host.read_file(path) else {
            continue;
        };
        parse_vscode_storage(&bytes, label, &mut projects);
    }

    let home = home_dir();
    for &root in JETBRAINS_ROOTS {
        if let Ok(entries) = host.list_files(root) {
            let mut scanned = 0usize;
            for entry in entries {
                if entry.is_directory || scanned >= 32 {
                    continue;
                }
                let file_name = entry
                    .path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if file_name != "recentprojects.xml" && file_name != "recentprojectdirectories.xml"
                {
                    continue;
                }
                scanned += 1;
                let Ok(bytes) = host.read_file(&entry.path) else {
                    continue;
                };
                let label = jetbrains_product_label(&entry.path);
                parse_jetbrains_xml(&bytes, home.as_deref(), &label, &mut projects);
            }
        }
    }

    let mut projects: Vec<_> = projects.into_values().collect();
    projects.sort_by(|left, right| {
        right
            .active_rank
            .cmp(&left.active_rank)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
    });
    projects.truncate(MAX_PROJECTS);
    projects
}

fn parse_vscode_storage(bytes: &[u8], label: &str, projects: &mut ProjectMap) {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };

    if let Some(window) = value.pointer("/windowsState/lastActiveWindow") {
        collect_vscode_window(window, label, 2, projects);
    }
    if let Some(windows) = value
        .pointer("/windowsState/openedWindows")
        .and_then(Value::as_array)
    {
        for window in windows {
            collect_vscode_window(window, label, 1, projects);
        }
    }
    if let Some(workspaces) = value
        .pointer("/profileAssociations/workspaces")
        .and_then(Value::as_object)
    {
        for uri in workspaces.keys() {
            insert_vscode_uri(uri, label, 1, projects);
        }
    }
    if let Some(backups) = value.pointer("/backupWorkspaces/workspaces") {
        collect_vscode_collection(backups, label, projects);
    }
}

fn collect_vscode_collection(value: &Value, label: &str, projects: &mut ProjectMap) {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_vscode_window(item, label, 1, projects);
            }
        }
        Value::Object(items) => {
            for (key, item) in items {
                insert_vscode_uri(key, label, 1, projects);
                collect_vscode_window(item, label, 1, projects);
            }
        }
        _ => {}
    }
}

fn collect_vscode_window(window: &Value, label: &str, active_rank: u8, projects: &mut ProjectMap) {
    if let Some(folder) = window.get("folder").and_then(Value::as_str) {
        insert_vscode_uri(folder, label, active_rank, projects);
    }
    if let Some(config_path) = window
        .pointer("/workspaceIdentifier/configPath")
        .and_then(Value::as_str)
    {
        insert_vscode_uri(config_path, label, active_rank, projects);
    }
    if let Some(config_path) = window.get("configPath").and_then(Value::as_str) {
        insert_vscode_uri(config_path, label, active_rank, projects);
    }
}

fn insert_vscode_uri(uri: &str, label: &str, active_rank: u8, projects: &mut ProjectMap) {
    let Some(path) = file_uri_to_path(uri).and_then(|path| validate_project_path(&path)) else {
        return;
    };
    insert_project(
        projects,
        Project {
            ide: Ide::VSCode,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: label.to_owned(),
            active_rank,
        },
    );
}

fn parse_jetbrains_xml(bytes: &[u8], home: Option<&str>, label: &str, projects: &mut ProjectMap) {
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return;
    };
    let Some(component) = component_body(xml, "RecentProjectsManager") else {
        return;
    };

    let mut paths = Vec::new();
    collect_tag_attributes(component, "<entry", "key", &mut paths, 128);
    for value in collection_option_values(component, "recentPaths") {
        paths.push(value);
    }

    for raw_path in paths {
        let Some(path) =
            expand_jetbrains_path(&raw_path, home).and_then(|path| validate_project_path(&path))
        else {
            continue;
        };
        insert_project(
            projects,
            Project {
                ide: Ide::IntelliJ,
                name: project_name(&path).unwrap_or_else(|| path.clone()),
                path,
                source: label.to_owned(),
                active_rank: 1,
            },
        );
    }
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

fn file_uri_to_path(uri: &str) -> Option<String> {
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

fn validate_project_path(path: &str) -> Option<String> {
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

fn project_name(path: &str) -> Option<String> {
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

fn jetbrains_product_label(path: &str) -> String {
    let parts: Vec<_> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let Some(options_index) = parts.iter().position(|part| *part == "options") else {
        return "IntelliJ IDEA".to_owned();
    };
    let Some(product) = options_index
        .checked_sub(1)
        .and_then(|index| parts.get(index))
    else {
        return "IntelliJ IDEA".to_owned();
    };
    if let Some(version) = product.strip_prefix("IntelliJIdea") {
        format!("IntelliJ IDEA {version}")
    } else if let Some(version) = product.strip_prefix("IdeaIC") {
        format!("IntelliJ IDEA Community {version}")
    } else {
        "IntelliJ IDEA".to_owned()
    }
}

fn insert_project(projects: &mut ProjectMap, project: Project) {
    if project.name.is_empty() || project.path.is_empty() {
        return;
    }
    let key = (
        match project.ide {
            Ide::VSCode => 0,
            Ide::IntelliJ => 1,
        },
        project.path.to_lowercase(),
    );
    match projects.get_mut(&key) {
        Some(existing) => {
            if project.active_rank > existing.active_rank {
                existing.active_rank = project.active_rank;
                existing.source = project.source;
            }
        }
        None => {
            projects.insert(key, project);
        }
    }
}

fn select_projects(projects: &[Project], scope_id: &str, query: &str, limit: u16) -> Vec<Project> {
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let limit = usize::from(limit.clamp(1, 50));
    let mut ranked: Vec<_> = projects
        .iter()
        .filter(|project| project.ide.scope_matches(scope_id))
        .filter_map(|project| {
            let score = search_score(project, &tokens)?;
            Some((score, project))
        })
        .collect();
    ranked.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| right.active_rank.cmp(&left.active_rank))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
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
    let ide = format!(
        "{} {} {}",
        project.ide.id(),
        project.ide.label(),
        project.source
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
        } else if ide.contains(token) {
            25
        } else {
            return None;
        };
        total += score;
    }
    Some(total)
}

fn query_item(project: Project) -> Option<QueryItem> {
    let reference = ProjectReference {
        ide: project.ide.id().to_owned(),
        path: project.path.clone(),
    };
    let action_argument = serde_json::to_string(&reference).ok()?;
    if action_argument.len() > MAX_ACTION_ARGUMENT_BYTES {
        return None;
    }
    Some(QueryItem {
        id: format!("{}:{:016x}", project.ide.id(), stable_hash(&project.path)),
        title: project.name,
        subtitle: format!("{} · {}", project.source, project.path),
        icon_kind: "code".to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: "open".to_owned(),
        action_argument,
    })
}

fn stable_hash(value: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn open_project(project: &Project, host: &impl ProjectHost) -> Result<String, String> {
    if let Ok(windows) = host.list_windows()
        && let Some(window) = find_open_window(project, &windows)
        && host.control_window(window.hwnd, &window.title).is_ok()
    {
        return Ok(format!(
            "已切换到 {} 项目 {}",
            project.ide.label(),
            project.name
        ));
    }

    let plan = launch_plan(project, host)?;
    host.spawn_process(&plan.program, &plan.args)?;
    Ok(format!(
        "已用 {} 打开项目 {}",
        project.ide.label(),
        project.name
    ))
}

fn launch_plan(project: &Project, host: &impl ProjectHost) -> Result<LaunchPlan, String> {
    let configured = host
        .setting(project.ide.program_setting())
        .unwrap_or_default();
    let configured = configured.trim();
    let program = if configured.is_empty() {
        project.ide.default_program()
    } else {
        project
            .ide
            .allowed_program(configured)
            .ok_or_else(|| format!("不支持的启动命令：{configured}"))?
    };
    Ok(LaunchPlan {
        program: program.to_owned(),
        args: vec![project.path.clone()],
    })
}

fn find_open_window(project: &Project, windows: &[WindowInfo]) -> Option<WindowInfo> {
    windows
        .iter()
        .filter(|window| process_matches(project.ide, &window.process_name))
        .filter_map(|window| {
            window_match_score(project, &window.title).map(|score| (score, window))
        })
        .max_by(|(left_score, left), (right_score, right)| {
            left_score
                .cmp(right_score)
                .then_with(|| right.title.cmp(&left.title))
                .then_with(|| right.hwnd.cmp(&left.hwnd))
        })
        .map(|(_, window)| window.clone())
}

fn process_matches(ide: Ide, process_name: &str) -> bool {
    let process = process_name.to_ascii_lowercase();
    match ide {
        Ide::VSCode => matches!(
            process.as_str(),
            "code.exe"
                | "code - insiders.exe"
                | "codium.exe"
                | "vscodium.exe"
                | "visual studio code"
                | "visual studio code - insiders"
                | "vscodium"
        ),
        Ide::IntelliJ => {
            (process.starts_with("idea") && process.ends_with(".exe"))
                || process.starts_with("intellij idea")
        }
    }
}

fn window_match_score(project: &Project, title: &str) -> Option<u8> {
    let title_lower = title.to_lowercase();
    let title_path = title_lower.replace('\\', "/");
    let project_path = project.path.to_lowercase().replace('\\', "/");
    if title_path.contains(&project_path) {
        return Some(100);
    }

    let name = project.name.to_lowercase();
    let segments = split_title_segments(title);
    let raw_candidate = match project.ide {
        Ide::VSCode => vscode_project_segment(&segments)?,
        Ide::IntelliJ => segments.first().copied()?,
    };
    let segment = raw_candidate.trim().to_lowercase();
    if segment.contains("[ssh:") || segment.contains("[wsl:") || segment.contains("[dev container:")
    {
        return None;
    }
    if segment == name {
        Some(90)
    } else if segment.starts_with(&name)
        && segment[name.len()..]
            .chars()
            .next()
            .is_some_and(|character| matches!(character, ' ' | '[' | '(' | '{'))
    {
        Some(80)
    } else {
        None
    }
}

fn vscode_project_segment<'a>(segments: &[&'a str]) -> Option<&'a str> {
    let app_index = segments.iter().rposition(|segment| {
        let segment = segment.trim().to_lowercase();
        segment.contains("visual studio code")
            || segment == "vscodium"
            || segment == "code - insiders"
    });
    match app_index {
        Some(index) if index > 0 => segments.get(index - 1).copied(),
        Some(_) => None,
        None if segments.len() == 1 => segments.first().copied(),
        None => None,
    }
}

fn split_title_segments(title: &str) -> Vec<&str> {
    let mut segments = vec![title];
    for separator in [" - ", " – ", " — ", " | "] {
        segments = segments
            .into_iter()
            .flat_map(|segment| segment.split(separator))
            .collect();
    }
    segments
}

fn failure(status: String) -> ActionResponse {
    ActionResponse {
        status,
        ..ActionResponse::default()
    }
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<IdeProjectsPlugin>()
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashMap};

    use super::*;

    #[derive(Default)]
    struct FakeCalls {
        focused: Vec<(i64, String)>,
        spawned: Vec<(String, Vec<String>)>,
    }

    #[derive(Default)]
    struct FakeHost {
        files: HashMap<String, Vec<u8>>,
        listings: HashMap<String, Vec<FileEntry>>,
        windows: Vec<WindowInfo>,
        settings: HashMap<String, String>,
        calls: RefCell<FakeCalls>,
    }

    impl ProjectHost for FakeHost {
        fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| "missing".to_owned())
        }

        fn list_files(&self, path: &str) -> Result<Vec<FileEntry>, String> {
            self.listings
                .get(path)
                .cloned()
                .ok_or_else(|| "missing".to_owned())
        }

        fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
            Ok(self.windows.clone())
        }

        fn control_window(&self, hwnd: i64, expected_title: &str) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .focused
                .push((hwnd, expected_title.to_owned()));
            Ok(())
        }

        fn spawn_process(&self, program: &str, args: &[String]) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .spawned
                .push((program.to_owned(), args.to_vec()));
            Ok(())
        }

        fn setting(&self, key: &str) -> Option<String> {
            self.settings.get(key).cloned()
        }
    }

    fn project(ide: Ide, name: &str, path: &str) -> Project {
        Project {
            ide,
            name: name.to_owned(),
            path: path.to_owned(),
            source: ide.label().to_owned(),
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
        parse_vscode_storage(storage, "VS Code", &mut projects);
        let projects: Vec<_> = projects.into_values().collect();
        assert_eq!(projects.len(), 3);
        assert!(projects.iter().any(|project| project.name == "pipit"
            && project.path == "d:\\code\\pipit"
            && project.active_rank == 2));
        assert!(projects.iter().any(
            |project| project.name == "demo" && project.path == "d:\\code\\demo.code-workspace"
        ));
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
        parse_jetbrains_xml(
            xml,
            Some(r"C:\Users\Test"),
            "IntelliJ IDEA 2025.3",
            &mut projects,
        );
        let projects: Vec<_> = projects.into_values().collect();
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().any(|project| {
            project.path == r"C:\Users\Test\IdeaProjects\beta & one"
                && project.source == "IntelliJ IDEA 2025.3"
        }));

        let mut mac_projects = ProjectMap::new();
        parse_jetbrains_xml(
            xml,
            Some("/Users/Test"),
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
    fn ranks_name_matches_above_path_matches_and_filters_scopes() {
        let projects = vec![
            project(Ide::VSCode, "pipit", r"D:\code\pipit"),
            project(Ide::VSCode, "other", r"D:\code\pipit\tools"),
            project(Ide::IntelliJ, "pipit-idea", r"D:\idea\pipit-idea"),
        ];
        let result = select_projects(&projects, "ide-projects", "pipit", 10);
        assert_eq!(result[0].name, "pipit");
        assert_eq!(result.len(), 3);

        let vscode = select_projects(&projects, "vscode", "", 10);
        assert_eq!(vscode.len(), 2);
        assert!(vscode.iter().all(|project| project.ide == Ide::VSCode));
    }

    #[test]
    fn focuses_matching_vscode_window_instead_of_spawning() {
        let host = FakeHost {
            windows: vec![WindowInfo {
                hwnd: 42,
                title: "main.rs - pipit - Visual Studio Code".to_owned(),
                process_name: "Code.exe".to_owned(),
                pid: 7,
            }],
            ..FakeHost::default()
        };
        let project = project(Ide::VSCode, "pipit", r"D:\code\pipit");
        let status = open_project(&project, &host).expect("focus project");
        assert!(status.contains("已切换"));
        assert_eq!(host.calls.borrow().focused.len(), 1);
        assert_eq!(host.calls.borrow().focused[0].0, 42);
        assert!(host.calls.borrow().spawned.is_empty());
    }

    #[test]
    fn launches_vscode_when_no_matching_window_exists() {
        let host = FakeHost::default();
        let project = project(Ide::VSCode, "pipit", r"D:\code\pipit");
        let status = open_project(&project, &host).expect("launch project");
        assert!(status.contains("已用"));
        let calls = host.calls.borrow();
        assert_eq!(calls.spawned.len(), 1);
        assert_eq!(calls.spawned[0].0, "code");
        assert_eq!(calls.spawned[0].1, vec![r"D:\code\pipit"]);
    }

    #[test]
    fn matches_idea_title_and_honors_program_setting() {
        let host = FakeHost {
            windows: vec![WindowInfo {
                hwnd: 88,
                title: "shop – Main.java".to_owned(),
                process_name: "idea64.exe".to_owned(),
                pid: 9,
            }],
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        let project = project(Ide::IntelliJ, "shop", r"D:\work\shop");
        open_project(&project, &host).expect("focus IDEA");
        assert_eq!(host.calls.borrow().focused[0].0, 88);

        let empty_host = FakeHost {
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        open_project(&project, &empty_host).expect("launch IDEA");
        assert_eq!(empty_host.calls.borrow().spawned[0].0, "idea64");
    }

    #[test]
    fn does_not_use_editor_file_names_as_project_matches() {
        let vscode = project(Ide::VSCode, "pipit", r"D:\code\pipit");
        assert_eq!(
            window_match_score(&vscode, "pipit - another-project - Visual Studio Code"),
            None
        );
        assert_eq!(
            window_match_score(&vscode, "main.rs - pipit - Visual Studio Code"),
            Some(90)
        );

        let idea = project(Ide::IntelliJ, "pipit", r"D:\code\pipit");
        assert_eq!(window_match_score(&idea, "another-project – pipit"), None);
        assert_eq!(window_match_score(&idea, "pipit – Main.java"), Some(90));
    }

    #[test]
    fn rejects_non_absolute_project_paths() {
        assert_eq!(validate_project_path("relative\\project"), None);
        assert_eq!(validate_project_path("relative/project"), None);
        assert_eq!(validate_project_path("C:\\project\nnext"), None);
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
    fn recognizes_macos_ide_application_names() {
        assert!(process_matches(Ide::VSCode, "Visual Studio Code"));
        assert!(process_matches(
            Ide::VSCode,
            "Visual Studio Code - Insiders"
        ));
        assert!(process_matches(Ide::VSCode, "VSCodium"));
        assert!(process_matches(Ide::IntelliJ, "IntelliJ IDEA"));
        assert!(process_matches(Ide::IntelliJ, "IntelliJ IDEA CE"));
        assert!(!process_matches(Ide::VSCode, "Safari"));
    }

    #[test]
    fn ordering_prefers_exact_name() {
        let mut low = project(Ide::VSCode, "my-pipit-tools", r"D:\x");
        let high = project(Ide::VSCode, "pipit", r"D:\y");
        low.active_rank = 9;
        let result = select_projects(&[low, high], "ide-projects", "pipit", 2);
        assert_eq!(result[0].name, "pipit");
        assert_eq!(search_score(&result[0], &["pipit".to_owned()]), Some(120));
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
