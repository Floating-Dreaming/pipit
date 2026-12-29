mod context;
mod launch;
mod providers;
mod scan;
mod sublime_session;
mod vscdb;
mod zed_db;

use std::time::Instant;

use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest,
    host::{self, FileEntry, WindowInfo},
};
use serde::{Deserialize, Serialize};

use context::{CONTEXT_COMMAND_ID, parse_context_action};
use launch::open_project;
use providers::{IdeProvider, provider_by_id};
use scan::{
    Project, QueryDiagnostics, ScopeCache, project_name, select_projects_with_diagnostics,
    validate_project_path,
};

pub(crate) const MAX_CONFIG_BYTES: u32 = 256 * 1024;
pub(crate) const MAX_WINDOWS: u16 = 300;
const MAX_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryMetadata {
    Directory,
    File { len: u64 },
    Missing,
    Denied,
    Other,
}

impl EntryMetadata {
    pub(crate) fn exists(self) -> bool {
        matches!(self, Self::Directory | Self::File { .. })
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ProjectReference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ide: Option<String>,
    path: String,
}

#[derive(Default)]
struct IdeProjectsPlugin {
    cache: ScopeCache,
}

impl IdeProjectsPlugin {
    fn maybe_log_diagnostics(&self, query: &QueryDiagnostics) {
        if std::env::var_os("PIPIT_IDE_PROJECTS_DIAGNOSTICS").is_none() {
            return;
        }
        eprintln!(
            "pipit-ide-projects diagnostics: {} {}",
            self.cache.diagnostics().summary(),
            query.summary()
        );
    }
}

impl PipitPlugin for IdeProjectsPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let (selected, query_diagnostics) = {
            let projects =
                self.cache
                    .projects_for_scope(&NativeProjectHost, &req.scope_id, Instant::now());
            select_projects_with_diagnostics(projects, &req.scope_id, &req.query, req.limit)
        };
        self.maybe_log_diagnostics(&query_diagnostics);
        selected.into_iter().filter_map(query_item).collect()
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        execute_action_request(&req, &NativeProjectHost)
    }
}

fn execute_action_request(req: &ActionRequest, host: &impl ProjectHost) -> ActionResponse {
    match req.command_id.as_str() {
        "open" => match parse_action_target(&req.argument) {
            Ok((provider, path)) => open_action_target(provider, path, host),
            Err(error) => failure(error),
        },
        CONTEXT_COMMAND_ID => match parse_context_action(&req.argument) {
            Ok((provider, path)) => open_action_target(provider, path, host),
            Err(error) => failure(error),
        },
        other => failure(format!("未知的插件命令：{other}")),
    }
}

fn open_action_target(
    provider: &'static IdeProvider,
    path: String,
    host: &impl ProjectHost,
) -> ActionResponse {
    let project = Project {
        provider,
        name: project_name(&path).unwrap_or_else(|| path.clone()),
        path,
        source: provider.label.to_owned(),
        active_rank: 0,
        recent_order: None,
    };
    match open_project(&project, host) {
        Ok(status) => ActionResponse {
            status,
            ..ActionResponse::default()
        },
        Err(error) => failure(error),
    }
}

pub(crate) trait ProjectHost {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, String>;
    fn read_file_range(
        &self,
        _path: &str,
        _offset: u64,
        _max_bytes: u32,
    ) -> Result<Vec<u8>, String> {
        Err("range read unavailable".to_owned())
    }
    fn metadata(&self, path: &str) -> EntryMetadata;
    fn list_files(&self, path: &str) -> Result<Vec<FileEntry>, String>;
    fn list_windows(&self) -> Result<Vec<WindowInfo>, String>;
    fn control_window(&self, hwnd: i64, expected_title: &str) -> Result<(), String>;
    fn spawn_process(&self, program: &str, args: &[String]) -> Result<(), String>;
    fn setting(&self, key: &str) -> Option<String>;
    fn home(&self) -> Option<String> {
        scan::local_home_dir()
    }
    fn path_service_available(&self) -> bool {
        false
    }
    fn resolve_read_path(&self, _path: &str) -> Result<String, String> {
        Err("host path service unavailable".to_owned())
    }
}

fn resolve_host_home(
    available: bool,
    resolve: impl FnOnce() -> Result<String, String>,
    local: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if available
        && let Ok(home) = resolve()
        && !home.trim().is_empty()
    {
        return Some(home);
    }
    local()
}

struct NativeProjectHost;

impl ProjectHost for NativeProjectHost {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
        host::read_file(path, 0, MAX_CONFIG_BYTES)
    }

    fn read_file_range(&self, path: &str, offset: u64, max_bytes: u32) -> Result<Vec<u8>, String> {
        host::read_file(path, offset, max_bytes)
    }

    fn metadata(&self, path: &str) -> EntryMetadata {
        let native =
            if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
                let Some(home) = self.home() else {
                    return EntryMetadata::Missing;
                };
                let Some(expanded) = scan::join_home_path(&home, rest) else {
                    return EntryMetadata::Missing;
                };
                expanded
            } else {
                path.to_owned()
            };
        scan::stat_metadata(std::path::Path::new(&native))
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

    fn home(&self) -> Option<String> {
        let available = host::path_service_available();
        resolve_host_home(available, host::resolve_home_path, scan::local_home_dir)
    }

    fn path_service_available(&self) -> bool {
        host::path_service_available()
    }

    fn resolve_read_path(&self, path: &str) -> Result<String, String> {
        host::resolve_read_path(path)
    }
}

fn resolve_reference(reference: &ProjectReference) -> Option<&'static IdeProvider> {
    let identifier = reference
        .provider_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            reference
                .ide
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })?;
    provider_by_id(identifier)
}

fn parse_action_target(argument: &str) -> Result<(&'static IdeProvider, String), String> {
    let reference: ProjectReference =
        serde_json::from_str(argument).map_err(|error| format!("项目参数无效：{error}"))?;
    let provider = resolve_reference(&reference).ok_or_else(|| "未知的 IDE 类型".to_owned())?;
    let path = validate_project_path(&reference.path)
        .ok_or_else(|| "项目路径无效或不受支持".to_owned())?;
    Ok((provider, path))
}

fn query_item(project: Project) -> Option<QueryItem> {
    let reference = ProjectReference {
        provider_id: Some(project.provider.id.to_owned()),
        ide: Some(project.provider.id.to_owned()),
        path: project.path.clone(),
    };
    let action_argument = serde_json::to_string(&reference).ok()?;
    if action_argument.len() > MAX_ACTION_ARGUMENT_BYTES {
        return None;
    }
    Some(QueryItem {
        id: format!(
            "{}:{:016x}",
            project.provider.id,
            stable_hash(&project.path)
        ),
        title: project.name,
        subtitle: format!("{} · {}", project.source, project.path),
        icon_kind: "code".to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: "open".to_owned(),
        action_argument,
        secondary_actions: Vec::new(),
        detail: None,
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

    use pipit_plugin_sdk::context::{
        ContextActionArgument, ContextActionSelection, ContextActionTarget, ContextActionTargetKind,
    };
    use pipit_plugin_sdk::host::FileEntry;

    use super::scan::{scan_projects_with_home, select_projects};
    use super::*;
    use crate::providers::providers;

    #[derive(Default)]
    struct FakeCalls {
        focused: Vec<(i64, String)>,
        spawned: Vec<(String, Vec<String>)>,
        reads: Vec<String>,
    }

    #[derive(Default)]
    struct FakeHost {
        files: HashMap<String, Vec<u8>>,
        listings: HashMap<String, Vec<FileEntry>>,
        windows: Vec<WindowInfo>,
        settings: HashMap<String, String>,
        fail_focus: bool,
        fail_spawn: Vec<String>,
        metadata: HashMap<String, EntryMetadata>,
        calls: RefCell<FakeCalls>,
    }

    fn test_metadata_fallback(path: &str) -> EntryMetadata {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".sublime_session") {
            EntryMetadata::File { len: 0 }
        } else if lower.ends_with(".code-workspace") || lower.ends_with(".sublime-project") {
            EntryMetadata::File { len: 64 }
        } else {
            EntryMetadata::Directory
        }
    }

    impl ProjectHost for FakeHost {
        fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
            let bytes = self
                .files
                .get(path)
                .cloned()
                .ok_or_else(|| "missing".to_owned())?;
            self.calls.borrow_mut().reads.push(path.to_owned());
            Ok(bytes)
        }

        fn read_file_range(
            &self,
            path: &str,
            offset: u64,
            max_bytes: u32,
        ) -> Result<Vec<u8>, String> {
            let bytes = self.files.get(path).ok_or_else(|| "missing".to_owned())?;
            let start = usize::try_from(offset).unwrap_or(usize::MAX);
            if start >= bytes.len() {
                return Ok(Vec::new());
            }
            let end = start
                .saturating_add(usize::try_from(max_bytes).unwrap_or(usize::MAX))
                .min(bytes.len());
            Ok(bytes[start..end].to_vec())
        }

        fn metadata(&self, path: &str) -> EntryMetadata {
            self.metadata
                .get(path)
                .copied()
                .unwrap_or_else(|| test_metadata_fallback(path))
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
            if self.fail_focus {
                Err("focus rejected".to_owned())
            } else {
                Ok(())
            }
        }

        fn spawn_process(&self, program: &str, args: &[String]) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .spawned
                .push((program.to_owned(), args.to_vec()));
            if self.fail_spawn.iter().any(|failed| failed == program) {
                Err(format!("cannot spawn {program}"))
            } else {
                Ok(())
            }
        }

        fn setting(&self, key: &str) -> Option<String> {
            self.settings.get(key).cloned()
        }
    }

    fn file_entry(path: &str) -> FileEntry {
        FileEntry {
            path: path.to_owned(),
            is_directory: false,
            size: 128,
            modified_unix_ms: 0,
        }
    }

    fn jetbrains_xml(path: &str) -> Vec<u8> {
        format!(
            r#"<application><component name="RecentProjectsManager"><option name="recentPaths"><list><option value="{path}" /></list></option></component></application>"#
        )
        .into_bytes()
    }

    const JETBRAINS_ROOT: &str = "~/AppData/Roaming/JetBrains";
    const SHARED_PATH: &str = r"D:\work\shared";

    #[test]
    fn scans_all_thirteen_providers_and_keeps_shared_paths_separate() {
        let mut host = FakeHost::default();
        let shared_storage =
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///d%3A/work/shared"}}}"#;
        for directory in ["Code", "Code - Insiders", "VSCodium"] {
            host.files.insert(
                format!("~/AppData/Roaming/{directory}/User/globalStorage/storage.json"),
                shared_storage.to_vec(),
            );
        }

        let product_dirs = [
            ("IntelliJIdea2025.3", "idea", "IntelliJ IDEA 2025.3"),
            ("PyCharmCE2025.1", "pycharm", "PyCharm Community 2025.1"),
            ("WebStorm2025.1", "webstorm", "WebStorm 2025.1"),
            ("GoLand2025.1", "goland", "GoLand 2025.1"),
            ("CLion2025.1", "clion", "CLion 2025.1"),
            ("Rider2025.1", "rider", "Rider 2025.1"),
            ("RustRover2025.1", "rustrover", "RustRover 2025.1"),
            ("PhpStorm2025.1", "phpstorm", "PhpStorm 2025.1"),
            ("DataGrip2025.1", "datagrip", "DataGrip 2025.1"),
            ("RubyMine2025.1", "rubymine", "RubyMine 2025.1"),
        ];
        let mut entries = Vec::new();
        for (directory, _, _) in product_dirs {
            let path = format!("{JETBRAINS_ROOT}\\{directory}\\options\\recentProjects.xml");
            host.files.insert(path.clone(), jetbrains_xml(SHARED_PATH));
            entries.push(file_entry(&path));
        }
        host.listings.insert(JETBRAINS_ROOT.to_owned(), entries);

        let projects = scan_projects_with_home(&host, Some(r"C:\Users\Test"));
        assert_eq!(projects.len(), 13);
        let mut ids: Vec<_> = projects.iter().map(|project| project.provider.id).collect();
        ids.sort_unstable();
        let expected_ids = [
            "clion",
            "datagrip",
            "goland",
            "idea",
            "phpstorm",
            "pycharm",
            "rider",
            "rubymine",
            "rustrover",
            "vscode",
            "vscode-insiders",
            "vscodium",
            "webstorm",
        ];
        assert_eq!(ids, expected_ids);
        for project in &projects {
            assert!(project.path.eq_ignore_ascii_case(SHARED_PATH));
        }

        for (directory, id, source) in product_dirs {
            let project = projects
                .iter()
                .find(|project| project.provider.id == id)
                .unwrap_or_else(|| panic!("missing provider {id} for {directory}"));
            assert_eq!(project.source, source);
        }
        assert_eq!(
            projects
                .iter()
                .find(|project| project.provider.id == "vscode")
                .unwrap()
                .source,
            "VS Code"
        );
        assert_eq!(
            projects
                .iter()
                .find(|project| project.provider.id == "vscode-insiders")
                .unwrap()
                .source,
            "VS Code Insiders"
        );
        assert_eq!(
            projects
                .iter()
                .find(|project| project.provider.id == "vscodium")
                .unwrap()
                .source,
            "VSCodium"
        );
    }

    #[test]
    fn unknown_jetbrains_products_and_malformed_xml_are_skipped() {
        let mut host = FakeHost::default();
        let entries = [
            format!("{JETBRAINS_ROOT}\\UnknownIDE2025.1\\options\\recentProjects.xml"),
            format!("{JETBRAINS_ROOT}\\IntelliJIdeaBeta\\options\\recentProjects.xml"),
            format!("{JETBRAINS_ROOT}\\IntelliJIdea2025.3\\options\\recentProjects.xml"),
            format!("{JETBRAINS_ROOT}\\WebStorm2025.1\\options\\recentProjectDirectories.xml"),
        ];
        host.files
            .insert(entries[0].clone(), jetbrains_xml(r"D:\unknown\project"));
        host.files
            .insert(entries[1].clone(), jetbrains_xml(r"D:\beta\project"));
        host.files.insert(
            entries[2].clone(),
            br#"<application><component name="RecentProjectsManager"><option name="recentPaths"><list><option value="D:\broken\project" /></list>"#.to_vec(),
        );
        host.files
            .insert(entries[3].clone(), vec![0xff, 0xfe, 0x00]);
        host.listings.insert(
            JETBRAINS_ROOT.to_owned(),
            entries.iter().map(|path| file_entry(path)).collect(),
        );

        let projects = scan_projects_with_home(&host, Some(r"C:\Users\Test"));
        assert!(projects.is_empty(), "unexpected projects: {projects:?}");
    }

    #[test]
    fn jetbrains_scan_is_fair_and_newest_version_wins_regardless_of_listing_order() {
        let providers = [
            ("idea", "IntelliJIdea", "2024.3", "2025.1"),
            ("pycharm", "PyCharm", "2024.3", "2025.1"),
            ("webstorm", "WebStorm", "2024.3", "2025.1"),
            ("goland", "GoLand", "2024.3", "2025.1"),
            ("clion", "CLion", "2024.3", "2025.1"),
            ("rider", "Rider", "2024.3", "2025.1"),
            ("rustrover", "RustRover", "2025.9", "2025.10"),
            ("phpstorm", "PhpStorm", "2024.3", "2025.1"),
            ("datagrip", "DataGrip", "2024.3", "2025.1"),
            ("rubymine", "RubyMine", "2024.3", "2025.1"),
        ];

        let build_host = |reverse: bool| {
            let mut host = FakeHost::default();
            let mut entries = Vec::new();
            for (id, prefix, old_version, new_version) in providers {
                let newest = format!(r"D:\projects\{id}\new-core");
                let newest_dirs = format!(r"D:\projects\{id}\new-dirs");
                let old = format!(r"D:\projects\{id}\old-core");
                let old_dirs = format!(r"D:\projects\{id}\old-dirs");

                let files = [
                    (
                        format!(
                            "{JETBRAINS_ROOT}\\{prefix}{new_version}\\options\\recentProjects.xml"
                        ),
                        &newest,
                    ),
                    (
                        format!(
                            "{JETBRAINS_ROOT}\\{prefix}{new_version}\\options\\recentProjectDirectories.xml"
                        ),
                        &newest_dirs,
                    ),
                    (
                        format!(
                            "{JETBRAINS_ROOT}\\{prefix}{old_version}\\options\\recentProjects.xml"
                        ),
                        &old,
                    ),
                    (
                        format!(
                            "{JETBRAINS_ROOT}\\{prefix}{old_version}\\options\\recentProjectDirectories.xml"
                        ),
                        &old_dirs,
                    ),
                ];
                for (path, project_path) in files {
                    host.files.insert(path.clone(), jetbrains_xml(project_path));
                    entries.push(file_entry(&path));
                }
            }
            if reverse {
                entries.reverse();
            }
            host.listings.insert(JETBRAINS_ROOT.to_owned(), entries);
            host
        };

        let first_host = build_host(false);
        let first_projects = scan_projects_with_home(&first_host, Some(r"C:\Users\Test"));
        let second_host = build_host(true);
        let second_projects = scan_projects_with_home(&second_host, Some(r"C:\Users\Test"));

        assert_eq!(first_projects.len(), 20);
        for (id, _, _, new_version) in providers {
            let projects: Vec<_> = first_projects
                .iter()
                .filter(|project| project.provider.id == id)
                .collect();
            assert_eq!(projects.len(), 2, "{id}: {projects:?}");
            let expected_source = format!("{} {new_version}", provider_by_id(id).unwrap().label);
            for project in projects {
                assert_eq!(project.source, expected_source, "{id}");
                assert!(
                    project.path.contains("\\new-"),
                    "stale project leaked: {}",
                    project.path
                );
            }
        }
        for id in ["rubymine", "rustrover", "webstorm"] {
            assert!(
                first_projects
                    .iter()
                    .any(|project| project.provider.id == id),
                "missing lexicographically late provider {id}"
            );
        }
        assert_eq!(
            first_projects
                .iter()
                .find(|project| project.provider.id == "rustrover")
                .unwrap()
                .source,
            "RustRover 2025.10"
        );

        let first_reads = first_host.calls.borrow().reads.clone();
        let second_reads = second_host.calls.borrow().reads.clone();
        assert!(first_reads.len() <= 32, "reads: {}", first_reads.len());
        assert_eq!(first_reads, second_reads);
        let bytes_read: usize = first_reads
            .iter()
            .map(|path| first_host.files[path].len())
            .sum();
        assert!(bytes_read <= 2 * 1024 * 1024, "bytes read: {bytes_read}");

        let summarize = |projects: &[Project]| {
            let mut rows: Vec<_> = projects
                .iter()
                .map(|project| {
                    (
                        project.provider.id,
                        project.name.clone(),
                        project.path.clone(),
                        project.source.clone(),
                    )
                })
                .collect();
            rows.sort();
            rows
        };
        assert_eq!(
            summarize(&first_projects),
            summarize(&second_projects),
            "listing order changed results"
        );
    }

    #[test]
    fn jetbrains_distribution_packages_keep_independent_newest_versions() {
        let mut host = FakeHost::default();
        let entries = [
            ("IntelliJIdea2025.3", r"D:\projects\idea-ultimate-2025.3"),
            ("IdeaIC2025.2", r"D:\projects\idea-community-2025.2"),
            ("PyCharm2025.1", r"D:\projects\pycharm-professional-2025.1"),
            ("PyCharmCE2025.1", r"D:\projects\pycharm-community-2025.1"),
            ("IntelliJIdea2024.3", r"D:\projects\idea-ultimate-2024.3"),
            ("IdeaIC2024.3", r"D:\projects\idea-community-2024.3"),
            ("PyCharm2024.3", r"D:\projects\pycharm-professional-2024.3"),
            ("PyCharmCE2024.3", r"D:\projects\pycharm-community-2024.3"),
        ];
        let mut listing = Vec::new();
        for (directory, path) in entries {
            let file = format!("{JETBRAINS_ROOT}\\{directory}\\options\\recentProjects.xml");
            host.files.insert(file.clone(), jetbrains_xml(path));
            listing.push(file_entry(&file));
        }
        host.listings.insert(JETBRAINS_ROOT.to_owned(), listing);

        let projects = scan_projects_with_home(&host, Some(r"C:\Users\Test"));
        assert_eq!(projects.len(), 4, "{projects:?}");
        let find = |path: &str| {
            projects
                .iter()
                .find(|project| project.path == path)
                .unwrap_or_else(|| panic!("missing {path}"))
        };
        let ultimate = find(r"D:\projects\idea-ultimate-2025.3");
        assert_eq!(ultimate.provider.id, "idea");
        assert_eq!(ultimate.source, "IntelliJ IDEA 2025.3");
        let community = find(r"D:\projects\idea-community-2025.2");
        assert_eq!(community.provider.id, "idea");
        assert_eq!(community.source, "IntelliJ IDEA Community 2025.2");
        let pycharm = find(r"D:\projects\pycharm-professional-2025.1");
        assert_eq!(pycharm.provider.id, "pycharm");
        assert_eq!(pycharm.source, "PyCharm 2025.1");
        let pycharm_ce = find(r"D:\projects\pycharm-community-2025.1");
        assert_eq!(pycharm_ce.provider.id, "pycharm");
        assert_eq!(pycharm_ce.source, "PyCharm Community 2025.1");
        assert!(
            projects
                .iter()
                .all(|project| !project.path.contains("-2024.3")),
            "older package versions leaked: {projects:?}"
        );
    }

    #[test]
    fn jetbrains_invalid_newest_version_falls_back_to_older_same_package() {
        let mut host = FakeHost::default();
        let newest = format!("{JETBRAINS_ROOT}\\IntelliJIdea2025.3\\options\\recentProjects.xml");
        let older = format!("{JETBRAINS_ROOT}\\IntelliJIdea2024.3\\options\\recentProjects.xml");
        let community = format!("{JETBRAINS_ROOT}\\IdeaIC2025.2\\options\\recentProjects.xml");
        host.files
            .insert(newest.clone(), b"<application><broken".to_vec());
        host.files.insert(
            older.clone(),
            jetbrains_xml(r"D:\projects\idea-ultimate-2024.3"),
        );
        host.files.insert(
            community.clone(),
            jetbrains_xml(r"D:\projects\idea-community-2025.2"),
        );
        host.listings.insert(
            JETBRAINS_ROOT.to_owned(),
            vec![
                file_entry(&newest),
                file_entry(&older),
                file_entry(&community),
            ],
        );

        let projects = scan_projects_with_home(&host, Some(r"C:\Users\Test"));
        assert_eq!(projects.len(), 2, "{projects:?}");
        let ultimate = projects
            .iter()
            .find(|project| project.path == r"D:\projects\idea-ultimate-2024.3")
            .expect("older ultimate fallback");
        assert_eq!(ultimate.source, "IntelliJ IDEA 2024.3");
        let community = projects
            .iter()
            .find(|project| project.path == r"D:\projects\idea-community-2025.2")
            .expect("community project");
        assert_eq!(community.source, "IntelliJ IDEA Community 2025.2");
    }

    #[test]
    fn repeated_storage_paths_dedup_per_provider_and_keep_macos_locations() {
        let mut host = FakeHost::default();
        let shared =
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///d%3A/work/shared"}}}"#;
        host.files.insert(
            "~/AppData/Roaming/Code/User/globalStorage/storage.json".to_owned(),
            shared.to_vec(),
        );
        host.files.insert(
            "~/Library/Application Support/Code/User/globalStorage/storage.json".to_owned(),
            shared.to_vec(),
        );
        host.files.insert(
            "~/Library/Application Support/VSCodium/User/globalStorage/storage.json".to_owned(),
            br#"{"windowsState":{"lastActiveWindow":{"folder":"file:///Users/test/mac-project/"}}}"#
                .to_vec(),
        );

        let projects = scan_projects_with_home(&host, Some(r"C:\Users\Test"));
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().any(|project| {
            project.provider.id == "vscode" && project.path.eq_ignore_ascii_case(SHARED_PATH)
        }));
        assert!(projects.iter().any(|project| {
            project.provider.id == "vscodium" && project.path == "/Users/test/mac-project"
        }));
    }

    #[test]
    fn legacy_action_arguments_map_to_legacy_providers() {
        assert_eq!(
            parse_action_target(r#"{"ide":"vscode","path":"D:\\code\\pipit"}"#)
                .unwrap()
                .0
                .id,
            "vscode"
        );
        assert_eq!(
            parse_action_target(r#"{"ide":"idea","path":"D:\\code\\pipit"}"#)
                .unwrap()
                .0
                .id,
            "idea"
        );
        assert_eq!(
            parse_action_target(r#"{"provider_id":"pycharm","path":"D:\\code\\pipit"}"#)
                .unwrap()
                .0
                .id,
            "pycharm"
        );
        assert_eq!(
            parse_action_target(
                r#"{"provider_id":"pycharm","ide":"idea","path":"D:\\code\\pipit"}"#
            )
            .unwrap()
            .0
            .id,
            "pycharm"
        );
        assert!(
            parse_action_target(
                r#"{"provider_id":"unknown","ide":"idea","path":"D:\\code\\pipit"}"#
            )
            .is_err()
        );
        assert!(parse_action_target(r#"{"path":"D:\\code\\pipit"}"#).is_err());
        assert!(
            parse_action_target(r#"{"provider_id":"vscode","path":"relative\\project"}"#).is_err()
        );
        assert!(
            parse_action_target(r#"{"provider_id":"vscode","path":"D:\\code\\pipit\nnext"}"#)
                .is_err()
        );
        assert!(parse_action_target("not json").is_err());
    }

    #[test]
    fn query_items_use_provider_id_and_keep_the_ide_alias() {
        let provider = provider_by_id("pycharm").unwrap();
        let project = Project {
            provider,
            name: "shop".to_owned(),
            path: r"D:\work\shop".to_owned(),
            source: "PyCharm Community 2025.1".to_owned(),
            active_rank: 2,
            recent_order: None,
        };
        let item = query_item(project).expect("query item");
        assert!(item.id.starts_with("pycharm:"));
        assert_eq!(item.subtitle, "PyCharm Community 2025.1 · D:\\work\\shop");
        let reference: ProjectReference =
            serde_json::from_str(&item.action_argument).expect("action argument");
        assert_eq!(reference.provider_id.as_deref(), Some("pycharm"));
        assert_eq!(reference.ide.as_deref(), Some("pycharm"));
        assert_eq!(reference.path, r"D:\work\shop");
        assert_eq!(resolve_reference(&reference).unwrap().id, "pycharm");

        let legacy_provider = provider_by_id("vscode").unwrap();
        let item = query_item(Project {
            provider: legacy_provider,
            name: "pipit".to_owned(),
            path: r"D:\code\pipit".to_owned(),
            source: "VS Code".to_owned(),
            active_rank: 1,
            recent_order: None,
        })
        .expect("query item");
        assert!(item.id.starts_with("vscode:"));
        let reference: ProjectReference =
            serde_json::from_str(&item.action_argument).expect("action argument");
        assert_eq!(reference.provider_id.as_deref(), Some("vscode"));
        assert_eq!(reference.ide.as_deref(), Some("vscode"));
    }

    #[test]
    fn query_results_keep_distinct_providers_for_the_same_path() {
        let vscode = provider_by_id("vscode").unwrap();
        let insiders = provider_by_id("vscode-insiders").unwrap();
        let projects = vec![
            Project {
                provider: vscode,
                name: "shared".to_owned(),
                path: SHARED_PATH.to_owned(),
                source: vscode.label.to_owned(),
                active_rank: 1,
                recent_order: None,
            },
            Project {
                provider: insiders,
                name: "shared".to_owned(),
                path: SHARED_PATH.to_owned(),
                source: insiders.label.to_owned(),
                active_rank: 1,
                recent_order: None,
            },
        ];
        let results = select_projects(&projects, "ide-projects", "", 10);
        assert_eq!(results.len(), 2);
        let items: Vec<_> = results.into_iter().filter_map(query_item).collect();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].id, items[1].id);
        assert!(items.iter().any(|item| item.id.starts_with("vscode:")));
        assert!(
            items
                .iter()
                .any(|item| item.id.starts_with("vscode-insiders:"))
        );
    }

    const CONTEXT_ACTION_PROVIDERS: [(&str, &str); 15] = [
        ("open_vscode", "vscode"),
        ("open_idea", "idea"),
        ("open_vscode_insiders", "vscode-insiders"),
        ("open_vscodium", "vscodium"),
        ("open_pycharm", "pycharm"),
        ("open_webstorm", "webstorm"),
        ("open_goland", "goland"),
        ("open_clion", "clion"),
        ("open_rider", "rider"),
        ("open_rustrover", "rustrover"),
        ("open_phpstorm", "phpstorm"),
        ("open_datagrip", "datagrip"),
        ("open_rubymine", "rubymine"),
        ("open_zed", "zed"),
        ("open_sublime", "sublime"),
    ];

    #[derive(Default)]
    struct TestManifest {
        header: String,
        plugin: HashMap<String, String>,
        permissions: HashMap<String, String>,
        settings: HashMap<String, HashMap<String, String>>,
        scopes: HashMap<String, HashMap<String, String>>,
        context_actions: HashMap<String, HashMap<String, String>>,
    }

    impl TestManifest {
        fn parse(text: &str) -> Self {
            #[derive(Clone, Copy)]
            enum Section {
                Root,
                Plugin,
                Permissions,
                Setting,
                Scope,
                ContextAction,
            }

            let mut manifest = Self {
                header: String::new(),
                ..Self::default()
            };
            let mut section = Section::Root;
            let mut current = String::new();
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if !line.starts_with('[') && !line.contains('=') {
                    assert!(manifest.header.is_empty(), "duplicate manifest header");
                    manifest.header = line.to_owned();
                    continue;
                }
                if let Some(inner) = line
                    .strip_prefix('[')
                    .and_then(|line| line.strip_suffix(']'))
                {
                    if inner == "plugin" {
                        section = Section::Plugin;
                        current.clear();
                    } else if inner == "permissions" {
                        section = Section::Permissions;
                        current.clear();
                    } else if let Some(name) = inner.strip_prefix("setting.") {
                        section = Section::Setting;
                        current = name.to_owned();
                        manifest.settings.entry(name.to_owned()).or_default();
                    } else if let Some(name) = inner.strip_prefix("scope.") {
                        section = Section::Scope;
                        current = name.to_owned();
                        manifest.scopes.entry(name.to_owned()).or_default();
                    } else if let Some(name) = inner.strip_prefix("context_action.") {
                        section = Section::ContextAction;
                        current = name.to_owned();
                        manifest.context_actions.entry(name.to_owned()).or_default();
                    } else {
                        panic!("unexpected manifest section `{inner}`");
                    }
                    continue;
                }
                let (key, value) = line
                    .split_once('=')
                    .unwrap_or_else(|| panic!("invalid manifest line `{line}`"));
                let (key, value) = (key.trim().to_owned(), value.trim().to_owned());
                match section {
                    Section::Root => panic!("unexpected root manifest line `{line}`"),
                    Section::Plugin => {
                        manifest.plugin.insert(key, value);
                    }
                    Section::Permissions => {
                        manifest.permissions.insert(key, value);
                    }
                    Section::Setting => {
                        manifest
                            .settings
                            .get_mut(&current)
                            .unwrap()
                            .insert(key, value);
                    }
                    Section::Scope => {
                        manifest
                            .scopes
                            .get_mut(&current)
                            .unwrap()
                            .insert(key, value);
                    }
                    Section::ContextAction => {
                        manifest
                            .context_actions
                            .get_mut(&current)
                            .unwrap()
                            .insert(key, value);
                    }
                }
            }
            manifest
        }
    }

    fn context_argument(action_id: &str, kind: ContextActionTargetKind, path: &str) -> String {
        ContextActionArgument::new(
            action_id,
            ContextActionTarget {
                kind,
                path: path.to_owned(),
            },
            ContextActionSelection {
                item_key: "42".to_owned(),
                source: "host.files".to_owned(),
            },
        )
        .encode_json()
        .expect("valid context action")
    }

    fn action_request(command_id: &str, argument: &str) -> ActionRequest {
        ActionRequest {
            command_id: command_id.to_owned(),
            argument: argument.to_owned(),
        }
    }

    #[test]
    fn manifest_v4_matches_providers_permissions_settings_scopes_and_context_actions() {
        let manifest = TestManifest::parse(include_str!("../manifest.pipit"));
        assert_eq!(manifest.header, "PIPIT-PLUGIN-V5");
        assert_eq!(
            manifest.plugin.get("id").map(String::as_str),
            Some("com.pipit.ide-projects")
        );
        assert_eq!(
            manifest.plugin.get("version").map(String::as_str),
            Some("0.5.0")
        );
        assert_eq!(
            manifest.plugin.get("host_api").map(String::as_str),
            Some("^2")
        );
        assert_eq!(
            manifest.plugin.get("runtime").map(String::as_str),
            Some("native")
        );
        assert_eq!(
            manifest.plugin.get("icon").map(String::as_str),
            Some("code")
        );
        assert_eq!(
            manifest
                .scopes
                .get("ide-projects")
                .and_then(|scope| scope.get("inline"))
                .map(String::as_str),
            Some("true"),
            "top-level ide-projects scope opts into the trusted inline lane"
        );
        for sub in ["vscode", "idea", "jetbrains", "zed", "sublime"] {
            assert!(
                !manifest
                    .scopes
                    .get(sub)
                    .is_some_and(|scope| scope.contains_key("inline")),
                "sub scope `{sub}` must stay out of inline"
            );
        }
        let description = manifest.plugin["description"].to_lowercase();
        for term in [
            "vs code",
            "vs code insiders",
            "vscodium",
            "intellij idea",
            "pycharm",
            "webstorm",
            "goland",
            "clion",
            "rider",
            "rustrover",
            "phpstorm",
            "datagrip",
            "rubymine",
            "zed",
            "sublime text",
            "文件夹",
        ] {
            assert!(description.contains(term), "description missing `{term}`");
        }

        assert_eq!(manifest.permissions.len(), 3);
        let filesystem_read = manifest.permissions["filesystem_read"].as_str();
        assert_eq!(
            filesystem_read,
            "~/AppData/Roaming/Code/User/globalStorage/storage.json, ~/AppData/Roaming/Code - Insiders/User/globalStorage/storage.json, ~/AppData/Roaming/VSCodium/User/globalStorage/storage.json, ~/AppData/Roaming/JetBrains, ~/Library/Application Support/Code/User/globalStorage/storage.json, ~/Library/Application Support/Code - Insiders/User/globalStorage/storage.json, ~/Library/Application Support/VSCodium/User/globalStorage/storage.json, ~/Library/Application Support/JetBrains, ~/AppData/Roaming/Code/User/globalStorage/state.vscdb, ~/AppData/Roaming/Code - Insiders/User/globalStorage/state.vscdb, ~/AppData/Roaming/VSCodium/User/globalStorage/state.vscdb, ~/Library/Application Support/Code/User/globalStorage/state.vscdb, ~/Library/Application Support/Code - Insiders/User/globalStorage/state.vscdb, ~/Library/Application Support/VSCodium/User/globalStorage/state.vscdb, ~/.vscode-shared/sharedStorage/state.vscdb, ~/.vscode-insiders-shared/sharedStorage/state.vscdb, ~/.vscode-oss-shared/sharedStorage/state.vscdb, ~/AppData/Local/Zed/db/0-stable/db.sqlite, ~/Library/Application Support/Zed/db/0-stable/db.sqlite, ~/AppData/Roaming/Sublime Text/Local/Session.sublime_session, ~/Library/Application Support/Sublime Text/Local/Session.sublime_session, ~/AppData/Roaming/Sublime Text 3/Local/Session.sublime_session, ~/Library/Application Support/Sublime Text 3/Local/Session.sublime_session"
        );
        let read_entries: Vec<&str> = filesystem_read.split(',').map(str::trim).collect();
        assert_eq!(read_entries.len(), 23);
        assert!(read_entries.len() <= 24);
        let read_set: std::collections::BTreeSet<&str> = read_entries.iter().copied().collect();
        assert_eq!(read_set.len(), 23, "filesystem_read roots must be unique");
        for entry in &read_entries {
            assert!(!entry.contains(['*', '?', '[']), "wildcard root: {entry}");
            assert!(!entry.ends_with("0-preview/db.sqlite"));
            assert!(!entry.ends_with("-wal") && !entry.ends_with("-shm"));
            assert!(!entry.contains("Sublime Text Dev"));
        }
        assert_eq!(
            manifest
                .permissions
                .get("window_control")
                .map(String::as_str),
            Some("list, focus")
        );
        let process_spawn = &manifest.permissions["process_spawn"];
        let allowed: Vec<&str> = process_spawn.split(',').map(str::trim).collect();
        assert_eq!(
            allowed,
            [
                "code",
                "code-insiders",
                "codium",
                "idea",
                "idea64",
                "pycharm",
                "pycharm64",
                "webstorm",
                "webstorm64",
                "goland",
                "goland64",
                "clion",
                "clion64",
                "rider",
                "rider64",
                "rustrover",
                "rustrover64",
                "phpstorm",
                "phpstorm64",
                "datagrip",
                "datagrip64",
                "rubymine",
                "rubymine64",
                "zed",
                "subl",
            ]
        );
        assert_eq!(allowed.len(), 25);
        for program in &allowed {
            assert!(!program.is_empty());
            assert!(
                program
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
            );
            assert!(!program.contains(['/', '\\', '*', '?', ':', '.']));
        }
        for provider in providers() {
            for candidate in provider
                .programs_for_platform(true)
                .into_iter()
                .chain(provider.programs_for_platform(false))
            {
                assert!(
                    allowed.contains(&candidate),
                    "{} candidate `{candidate}` missing from process_spawn",
                    provider.id
                );
            }
        }

        assert_eq!(manifest.settings.len(), 2);
        let vscode_setting = &manifest.settings["vscode_program"];
        assert_eq!(
            vscode_setting.get("type").map(String::as_str),
            Some("select")
        );
        assert_eq!(
            vscode_setting.get("options").map(String::as_str),
            Some("auto, code, code-insiders, codium")
        );
        assert_eq!(
            vscode_setting.get("default").map(String::as_str),
            Some("auto")
        );
        assert!(vscode_setting["description"].contains("auto"));
        let idea_setting = &manifest.settings["idea_program"];
        assert_eq!(
            idea_setting.get("options").map(String::as_str),
            Some("idea, idea64")
        );
        assert_eq!(
            idea_setting.get("default").map(String::as_str),
            Some("idea")
        );
        assert!(idea_setting["description"].contains("IntelliJ IDEA"));
        assert!(idea_setting["description"].contains("JetBrains"));

        assert_eq!(manifest.scopes.len(), 6);
        for scope_id in [
            "ide-projects",
            "vscode",
            "idea",
            "jetbrains",
            "zed",
            "sublime",
        ] {
            let scope = manifest
                .scopes
                .get(scope_id)
                .unwrap_or_else(|| panic!("missing scope {scope_id}"));
            assert!(!scope["label"].is_empty());
            assert!(scope["label"].chars().count() <= 32);
            assert!(!scope["placeholder"].is_empty());
            assert!(scope["placeholder"].chars().count() <= 80);
            let keywords: Vec<_> = scope["keywords"].split(',').map(str::trim).collect();
            assert!(!keywords.is_empty());
            assert!(keywords.len() <= 16);
        }
        assert_eq!(manifest.scopes["vscode"]["parent"], "ide-projects");
        assert_eq!(manifest.scopes["idea"]["parent"], "ide-projects");
        assert_eq!(manifest.scopes["jetbrains"]["parent"], "ide-projects");
        assert_eq!(manifest.scopes["zed"]["parent"], "ide-projects");
        assert_eq!(manifest.scopes["sublime"]["parent"], "ide-projects");
        let root_keywords = &manifest.scopes["ide-projects"]["keywords"];
        assert!(root_keywords.contains("vscode insiders"));
        assert!(root_keywords.contains("vscodium"));
        assert!(root_keywords.contains("jetbrains"));
        assert!(root_keywords.contains("zed"));
        assert!(root_keywords.contains("sublime text"));
        assert!(manifest.scopes["zed"]["keywords"].contains("zed"));
        assert!(manifest.scopes["sublime"]["keywords"].contains("sublime"));
        let vscode_keywords = &manifest.scopes["vscode"]["keywords"];
        assert!(vscode_keywords.contains("insiders"));
        assert!(vscode_keywords.contains("vscodium"));
        let idea_keywords = &manifest.scopes["idea"]["keywords"];
        assert!(idea_keywords.contains("intellij"));
        let jetbrains_keywords = &manifest.scopes["jetbrains"]["keywords"];
        for provider in providers().filter(|provider| provider.is_jetbrains()) {
            let label = provider.label.to_ascii_lowercase();
            assert!(
                jetbrains_keywords.contains(&label),
                "jetbrains scope missing `{label}`"
            );
        }

        let expected_actions: [(&str, &str, &str); 15] = [
            ("open_vscode", "Open in VS Code", "90"),
            ("open_idea", "Open in IntelliJ IDEA", "90"),
            ("open_vscode_insiders", "Open in VS Code Insiders", "70"),
            ("open_vscodium", "Open in VSCodium", "70"),
            ("open_pycharm", "Open in PyCharm", "70"),
            ("open_webstorm", "Open in WebStorm", "70"),
            ("open_goland", "Open in GoLand", "70"),
            ("open_clion", "Open in CLion", "70"),
            ("open_rider", "Open in Rider", "70"),
            ("open_rustrover", "Open in RustRover", "70"),
            ("open_phpstorm", "Open in PhpStorm", "70"),
            ("open_datagrip", "Open in DataGrip", "70"),
            ("open_rubymine", "Open in RubyMine", "70"),
            ("open_zed", "Open in Zed", "60"),
            ("open_sublime", "Open in Sublime Text", "60"),
        ];
        assert_eq!(manifest.context_actions.len(), 15);
        assert!(manifest.context_actions.len() <= 24);
        let mut priorities: Vec<u8> = manifest
            .context_actions
            .values()
            .map(|action| action["priority"].parse().expect("numeric priority"))
            .collect();
        priorities.sort_unstable_by(|left, right| right.cmp(left));
        assert_eq!(
            priorities,
            [90, 90, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 60, 60]
        );
        for (action_id, label, priority) in expected_actions {
            let action = manifest
                .context_actions
                .get(action_id)
                .unwrap_or_else(|| panic!("missing context action {action_id}"));
            assert_eq!(action.len(), 5);
            assert_eq!(action.get("label").map(String::as_str), Some(label));
            assert_eq!(
                action.get("command").map(String::as_str),
                Some("open_from_context")
            );
            assert_eq!(action.get("targets").map(String::as_str), Some("folder"));
            assert_eq!(
                action.get("platforms").map(String::as_str),
                Some("windows, macos")
            );
            assert_eq!(action.get("priority").map(String::as_str), Some(priority));
        }
        for (action_id, provider_id) in CONTEXT_ACTION_PROVIDERS {
            assert_eq!(
                context::provider_for_context_action(action_id)
                    .expect("mapped context action")
                    .id,
                provider_id
            );
            assert!(manifest.context_actions.contains_key(action_id));
        }
    }

    #[test]
    fn context_action_handler_maps_all_providers_and_passes_only_path_argv() {
        let path = r"D:\work\context folder";
        for (action_id, provider_id) in CONTEXT_ACTION_PROVIDERS {
            let host = FakeHost::default();
            let response = execute_action_request(
                &action_request(
                    CONTEXT_COMMAND_ID,
                    &context_argument(action_id, ContextActionTargetKind::Folder, path),
                ),
                &host,
            );
            let provider = provider_by_id(provider_id).unwrap();
            assert!(
                response
                    .status
                    .contains(&format!("已用 {} 打开项目", provider.label)),
                "{action_id}: {}",
                response.status
            );
            let calls = host.calls.borrow();
            assert_eq!(calls.spawned.len(), 1, "{action_id}");
            assert_eq!(
                calls.spawned[0].0,
                provider.programs_for_platform(cfg!(windows))[0]
            );
            let expected_args = launch::launch_arguments(
                provider,
                scan::ProjectEntryKind::Directory,
                path,
                cfg!(windows),
            );
            assert_eq!(calls.spawned[0].1, expected_args, "{action_id}");
            assert!(calls.focused.is_empty());
        }
    }

    #[test]
    fn context_action_default_auto_and_legacy_program_settings() {
        for (action_id, expected) in [
            ("open_vscode", "code"),
            ("open_vscode_insiders", "code-insiders"),
            ("open_vscodium", "codium"),
        ] {
            let host = FakeHost {
                settings: HashMap::from([("vscode_program".to_owned(), "auto".to_owned())]),
                ..FakeHost::default()
            };
            let response = execute_action_request(
                &action_request(
                    CONTEXT_COMMAND_ID,
                    &context_argument(action_id, ContextActionTargetKind::Folder, r"D:\work\shop"),
                ),
                &host,
            );
            assert!(response.status.contains("已用"), "{}", response.status);
            let calls = host.calls.borrow();
            assert_eq!(calls.spawned[0].0, expected, "{action_id}");
            assert_eq!(calls.spawned[0].1, vec![r"D:\work\shop".to_owned()]);
        }

        let host = FakeHost {
            settings: HashMap::from([("vscode_program".to_owned(), "code".to_owned())]),
            ..FakeHost::default()
        };
        execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_vscode_insiders",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert_eq!(host.calls.borrow().spawned[0].0, "code");

        let host = FakeHost {
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_pycharm",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert_eq!(host.calls.borrow().spawned[0].0, "pycharm");

        let host = FakeHost {
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_idea",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert_eq!(host.calls.borrow().spawned[0].0, "idea64");
    }

    #[test]
    fn context_action_focuses_unique_window_or_falls_back_to_structured_launch() {
        let window = |hwnd| WindowInfo {
            hwnd,
            title: "shop – main.py".to_owned(),
            process_name: if cfg!(windows) {
                "pycharm64.exe".to_owned()
            } else {
                "PyCharm".to_owned()
            },
            pid: 9,
        };
        let host = FakeHost {
            windows: vec![window(77)],
            ..FakeHost::default()
        };
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_pycharm",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert!(response.status.contains("已切换"), "{}", response.status);
        assert_eq!(host.calls.borrow().focused.len(), 1);
        assert_eq!(host.calls.borrow().focused[0].0, 77);
        assert!(host.calls.borrow().spawned.is_empty());

        let host = FakeHost {
            windows: vec![window(77)],
            fail_focus: true,
            ..FakeHost::default()
        };
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_pycharm",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert!(response.status.contains("已用"), "{}", response.status);
        assert_eq!(host.calls.borrow().focused.len(), 1);
        assert_eq!(host.calls.borrow().spawned.len(), 1);
        assert_eq!(
            host.calls.borrow().spawned[0].1,
            vec![r"D:\work\shop".to_owned()]
        );

        let mut second = window(78);
        second.title = "shop – other.py".to_owned();
        let host = FakeHost {
            windows: vec![window(77), second],
            ..FakeHost::default()
        };
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_pycharm",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert!(response.status.contains("已用"), "{}", response.status);
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned.len(), 1);
    }

    #[test]
    fn context_action_failures_name_provider_candidates_and_jetbrains_hint() {
        let pycharm = provider_by_id("pycharm").unwrap();
        let candidates: Vec<String> = pycharm
            .programs_for_platform(cfg!(windows))
            .into_iter()
            .map(str::to_owned)
            .collect();
        let host = FakeHost {
            fail_spawn: candidates.clone(),
            ..FakeHost::default()
        };
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_pycharm",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert!(response.status.contains("PyCharm"), "{}", response.status);
        assert!(
            response.status.contains(&candidates.join(", ")),
            "{}",
            response.status
        );
        assert!(
            response
                .status
                .contains("请在 JetBrains Toolbox 启用 Shell scripts"),
            "{}",
            response.status
        );
        assert_eq!(host.calls.borrow().spawned.len(), candidates.len());
        for (_, args) in &host.calls.borrow().spawned {
            assert_eq!(args, &vec![r"D:\work\shop".to_owned()]);
        }

        let vscodium = provider_by_id("vscodium").unwrap();
        let candidates = vscodium.programs_for_platform(cfg!(windows)).join(", ");
        let host = FakeHost {
            fail_spawn: vscodium
                .programs_for_platform(cfg!(windows))
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ..FakeHost::default()
        };
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument(
                    "open_vscodium",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
            ),
            &host,
        );
        assert!(response.status.contains("VSCodium"), "{}", response.status);
        assert!(response.status.contains(&candidates), "{}", response.status);
        assert!(!response.status.contains("Toolbox"), "{}", response.status);
    }

    #[test]
    fn context_action_accepts_host_valid_path_above_scan_limit() {
        let path = format!("C:\\{}", "a".repeat(1500));
        assert!(path.len() > 1024 && path.len() <= 2048);
        let host = FakeHost::default();
        let response = execute_action_request(
            &action_request(
                CONTEXT_COMMAND_ID,
                &context_argument("open_vscode", ContextActionTargetKind::Folder, &path),
            ),
            &host,
        );
        assert!(response.status.contains("已用"), "{}", response.status);
        assert_eq!(host.calls.borrow().spawned.len(), 1);
        assert_eq!(host.calls.borrow().spawned[0].1, vec![path]);
    }

    #[test]
    fn unknown_commands_and_invalid_context_requests_do_not_touch_host() {
        let valid = context_argument(
            "open_vscode",
            ContextActionTargetKind::Folder,
            r"D:\work\shop",
        );
        let host = FakeHost::default();
        let response = execute_action_request(&action_request("open_everything", &valid), &host);
        assert!(
            response.status.contains("未知的插件命令"),
            "{}",
            response.status
        );
        assert!(host.calls.borrow().focused.is_empty());
        assert!(host.calls.borrow().spawned.is_empty());
        assert!(host.calls.borrow().reads.is_empty());

        for (argument, expected) in [
            (
                context_argument(
                    "open_unknown",
                    ContextActionTargetKind::Folder,
                    r"D:\work\shop",
                ),
                "未知的上下文动作",
            ),
            (
                context_argument(
                    "open_vscode",
                    ContextActionTargetKind::File,
                    r"D:\work\shop",
                ),
                "仅支持文件夹",
            ),
            (
                context_argument(
                    "open_vscode",
                    ContextActionTargetKind::Folder,
                    "relative/shop",
                ),
                "路径无效",
            ),
            ("not json".to_owned(), "上下文动作参数无效"),
        ] {
            let response =
                execute_action_request(&action_request(CONTEXT_COMMAND_ID, &argument), &host);
            assert!(response.status.contains(expected), "{}", response.status);
            assert!(host.calls.borrow().focused.is_empty());
            assert!(host.calls.borrow().spawned.is_empty());
            assert!(host.calls.borrow().reads.is_empty());
        }
    }

    #[test]
    fn legacy_open_command_keeps_provider_id_and_ide_compatibility() {
        for (argument, expected_program) in [
            (r#"{"ide":"vscode","path":"D:\\code\\pipit"}"#, "code"),
            (
                r#"{"provider_id":"pycharm","path":"D:\\work\\shop"}"#,
                "pycharm",
            ),
        ] {
            let host = FakeHost::default();
            let response = execute_action_request(&action_request("open", argument), &host);
            assert!(response.status.contains("已用"), "{}", response.status);
            let calls = host.calls.borrow();
            assert_eq!(calls.spawned[0].0, expected_program);
            assert_eq!(calls.spawned[0].1.len(), 1);
        }
    }

    #[test]
    fn same_name_posix_projects_stay_distinct_in_query_items() {
        let vscode = provider_by_id("vscode").unwrap();
        let projects = vec![
            Project {
                provider: vscode,
                name: "App".to_owned(),
                path: "/Users/alice/App".to_owned(),
                source: vscode.label.to_owned(),
                active_rank: 1,
                recent_order: None,
            },
            Project {
                provider: vscode,
                name: "app".to_owned(),
                path: "/Users/alice/app".to_owned(),
                source: vscode.label.to_owned(),
                active_rank: 1,
                recent_order: None,
            },
        ];
        let selected = select_projects(&projects, "ide-projects", "APP", 10);
        assert_eq!(selected.len(), 2);
        let items: Vec<_> = selected.into_iter().filter_map(query_item).collect();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].id, items[1].id);
        assert!(
            items
                .iter()
                .any(|item| item.subtitle.contains("/Users/alice/App"))
        );
        assert!(
            items
                .iter()
                .any(|item| item.subtitle.contains("/Users/alice/app"))
        );
    }

    #[test]
    fn host_home_wins_for_new_hosts_and_old_hosts_fall_back_locally() {
        assert_eq!(
            resolve_host_home(
                false,
                || panic!("old host must not receive ResolveHome"),
                || Some("/local/home".to_owned()),
            )
            .as_deref(),
            Some("/local/home")
        );
        assert_eq!(
            resolve_host_home(
                true,
                || Ok("/host/home".to_owned()),
                || Some("/local/home".to_owned()),
            )
            .as_deref(),
            Some("/host/home")
        );
        assert_eq!(
            resolve_host_home(
                true,
                || Ok("   ".to_owned()),
                || Some("/local/home".to_owned()),
            )
            .as_deref(),
            Some("/local/home")
        );
        assert_eq!(
            resolve_host_home(
                true,
                || Err("home unavailable".to_owned()),
                || Some("/local/home".to_owned()),
            )
            .as_deref(),
            Some("/local/home")
        );
    }

    #[test]
    fn actions_recheck_existence_and_do_not_leak_missing_path() {
        let path = r"D:\secret\shop";
        let host = FakeHost {
            metadata: HashMap::from([(path.to_owned(), EntryMetadata::Missing)]),
            ..FakeHost::default()
        };
        for (command, argument) in [
            (
                CONTEXT_COMMAND_ID,
                context_argument("open_zed", ContextActionTargetKind::Folder, path),
            ),
            (
                CONTEXT_COMMAND_ID,
                context_argument("open_sublime", ContextActionTargetKind::Folder, path),
            ),
            (
                "open",
                r#"{"provider_id":"zed","path":"D:\\secret\\shop"}"#.to_owned(),
            ),
        ] {
            let response = execute_action_request(&action_request(command, &argument), &host);
            assert!(response.status.contains("不存在"), "{}", response.status);
            assert!(!response.status.contains(path), "{}", response.status);
            assert!(host.calls.borrow().focused.is_empty());
            assert!(host.calls.borrow().spawned.is_empty());
            assert!(host.calls.borrow().reads.is_empty());
        }
    }
}
