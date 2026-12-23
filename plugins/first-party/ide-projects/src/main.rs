mod launch;
mod providers;
mod scan;

use std::time::{Duration, Instant};

use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest,
    host::{self, FileEntry, WindowInfo},
};
use serde::{Deserialize, Serialize};

use launch::open_project;
use providers::{IdeProvider, provider_by_id};
use scan::{Project, project_name, scan_projects, select_projects, validate_project_path};

const SCAN_TTL: Duration = Duration::from_secs(5);
pub(crate) const MAX_CONFIG_BYTES: u32 = 256 * 1024;
pub(crate) const MAX_WINDOWS: u16 = 300;
const MAX_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct ProjectReference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ide: Option<String>,
    path: String,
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
        let (provider, path) = match parse_action_target(&req.argument) {
            Ok(target) => target,
            Err(error) => return failure(error),
        };
        let project = Project {
            provider,
            name: project_name(&path).unwrap_or_else(|| path.clone()),
            path,
            source: provider.label.to_owned(),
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

pub(crate) trait ProjectHost {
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

    use pipit_plugin_sdk::host::FileEntry;

    use super::scan::scan_projects_with_home;
    use super::*;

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
        calls: RefCell<FakeCalls>,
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
            },
            Project {
                provider: insiders,
                name: "shared".to_owned(),
                path: SHARED_PATH.to_owned(),
                source: insiders.label.to_owned(),
                active_rank: 1,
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
}
