//! Window focusing and controlled program launching for IDE projects.

use pipit_plugin_sdk::host::WindowInfo;

use crate::providers::{IdeFamily, IdeProvider, split_title_segments};
use crate::scan::{Project, ProjectEntryKind, looks_like_windows_path, project_entry_kind};
use crate::{EntryMetadata, ProjectHost};

const VSCODE_PROGRAM_SETTING: &str = "vscode_program";
const IDEA_PROGRAM_SETTING: &str = "idea_program";
const LEGACY_VSCODE_PROGRAMS: &[&str] = &["code", "code-insiders", "codium"];
const LEGACY_IDEA_PROGRAMS: &[&str] = &["idea", "idea64"];

const REMOTE_TITLE_MARKERS: &[&str] = &[
    "[ssh:",
    "[wsl:",
    "[dev container:",
    "[dev-container:",
    "[container:",
    "[remote",
];

pub(crate) fn open_project(project: &Project, host: &impl ProjectHost) -> Result<String, String> {
    let kind = project_entry_kind(project.provider, &project.path);
    let exists = matches!(
        (kind, host.metadata(&project.path)),
        (ProjectEntryKind::Directory, EntryMetadata::Directory)
            | (
                ProjectEntryKind::VsCodeWorkspace | ProjectEntryKind::SublimeProject,
                EntryMetadata::File { .. }
            )
    );
    if !exists {
        return Err(format!("{} 项目不存在或类型不匹配", project.provider.label));
    }

    if let Ok(windows) = host.list_windows()
        && let Some(window) = find_open_window(project, &windows)
        && host.control_window(window.hwnd, &window.title).is_ok()
    {
        return Ok(format!(
            "已切换到 {} 项目 {}",
            project.provider.label, project.name
        ));
    }

    let programs = launch_programs(project, host)?;
    let args = launch_arguments(project.provider, kind, &project.path, cfg!(windows));
    let mut last_error = None;
    for program in &programs {
        match host.spawn_process(program, &args) {
            Ok(()) => {
                return Ok(format!(
                    "已用 {} 打开项目 {}",
                    project.provider.label, project.name
                ));
            }
            Err(error) => last_error = Some(error),
        }
    }
    let detail = last_error.unwrap_or_else(|| "没有可用的启动程序".to_owned());
    Err(launch_failure_message(project.provider, &programs, &detail))
}

fn launch_failure_message(provider: &IdeProvider, tried: &[String], detail: &str) -> String {
    let mut message = format!(
        "{} 启动失败（已尝试：{}）：{detail}",
        provider.label,
        tried.join(", ")
    );
    match provider.family {
        IdeFamily::JetBrains => {
            message.push_str("；请在 JetBrains Toolbox 启用 Shell scripts");
        }
        IdeFamily::Zed => {
            message.push_str("；请安装 Zed 官方 CLI（zed）并确保其在 PATH 中");
        }
        IdeFamily::Sublime => {
            message.push_str("；请安装 Sublime Text 官方命令行工具（subl）并确保其在 PATH 中");
        }
        IdeFamily::VSCode => {}
    }
    message
}

pub(crate) fn launch_arguments(
    provider: &IdeProvider,
    kind: ProjectEntryKind,
    path: &str,
    windows: bool,
) -> Vec<String> {
    match provider.family {
        IdeFamily::Zed => {
            if windows {
                vec![path.to_owned()]
            } else {
                vec!["--stable".to_owned(), path.to_owned()]
            }
        }
        IdeFamily::Sublime => {
            if kind == ProjectEntryKind::SublimeProject {
                vec!["--project".to_owned(), path.to_owned()]
            } else {
                vec![path.to_owned()]
            }
        }
        IdeFamily::VSCode | IdeFamily::JetBrains => vec![path.to_owned()],
    }
}

fn launch_programs(project: &Project, host: &impl ProjectHost) -> Result<Vec<String>, String> {
    let vscode_setting = if project.provider.is_vscode() {
        host.setting(VSCODE_PROGRAM_SETTING)
    } else {
        None
    };
    let idea_setting = if project.provider.id == "idea" {
        host.setting(IDEA_PROGRAM_SETTING)
    } else {
        None
    };
    resolve_launch_programs(
        project.provider,
        vscode_setting.as_deref(),
        idea_setting.as_deref(),
        cfg!(windows),
    )
}

/// Resolves ordered launch candidates for a provider.
///
/// `vscode_program` keeps the legacy family override: `auto` (or a missing
/// value) uses the provider's own program, while `code`, `code-insiders`, or
/// `codium` override every VS Code-family provider. `idea_program` only
/// affects the `idea` provider and moves `idea`/`idea64` to the front while
/// keeping the other candidate as a fallback.
pub(crate) fn resolve_launch_programs(
    provider: &IdeProvider,
    vscode_setting: Option<&str>,
    idea_setting: Option<&str>,
    windows: bool,
) -> Result<Vec<String>, String> {
    match provider.family {
        IdeFamily::VSCode => {
            let configured = vscode_setting.unwrap_or_default().trim();
            if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
                return Ok(provider
                    .programs_for_platform(windows)
                    .into_iter()
                    .map(str::to_owned)
                    .collect());
            }
            if LEGACY_VSCODE_PROGRAMS.contains(&configured) {
                return Ok(vec![configured.to_owned()]);
            }
            let candidates = provider.programs_for_platform(windows).join(", ");
            Err(format!(
                "{} 不支持的启动命令：{configured}（可选：auto, code, code-insiders, codium；该产品默认候选：{candidates}）",
                provider.label
            ))
        }
        IdeFamily::JetBrains => {
            let base = provider.programs_for_platform(windows);
            if provider.id != "idea" {
                return Ok(base.into_iter().map(str::to_owned).collect());
            }
            let configured = idea_setting.unwrap_or_default().trim();
            if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
                return Ok(base.into_iter().map(str::to_owned).collect());
            }
            if !LEGACY_IDEA_PROGRAMS.contains(&configured) {
                let candidates = base.join(", ");
                return Err(format!(
                    "{} 不支持的启动命令：{configured}（可选：auto, idea, idea64；该产品默认候选：{candidates}）；请在 JetBrains Toolbox 启用 Shell scripts",
                    provider.label
                ));
            }
            let configured = configured.to_owned();
            let mut programs = vec![configured.clone()];
            programs.extend(
                base.into_iter()
                    .filter(|program| *program != configured)
                    .map(str::to_owned),
            );
            Ok(programs)
        }
        IdeFamily::Zed | IdeFamily::Sublime => Ok(provider
            .programs_for_platform(windows)
            .into_iter()
            .map(str::to_owned)
            .collect()),
    }
}

/// Returns the unique highest-scoring matching window, or `None` when no
/// visible window matches or the best score is tied. Hidden windows are not
/// part of the host window snapshot.
pub(crate) fn find_open_window(project: &Project, windows: &[WindowInfo]) -> Option<WindowInfo> {
    let mut best: Option<(u8, &WindowInfo)> = None;
    let mut tied = false;
    for window in windows {
        if !project.provider.process_matches(&window.process_name) {
            continue;
        }
        let Some(score) = window_match_score(project, &window.title) else {
            continue;
        };
        match best {
            None => {
                best = Some((score, window));
                tied = false;
            }
            Some((best_score, _)) if score > best_score => {
                best = Some((score, window));
                tied = false;
            }
            Some((best_score, _)) if score == best_score => {
                tied = true;
            }
            _ => {}
        }
    }
    if tied {
        None
    } else {
        best.map(|(_, window)| window.clone())
    }
}

pub(crate) fn window_match_score(project: &Project, title: &str) -> Option<u8> {
    let title_lower = title.to_lowercase();
    if has_remote_marker(&title_lower) {
        return None;
    }
    let marker_family = matches!(project.provider.family, IdeFamily::Zed | IdeFamily::Sublime);
    if marker_family {
        if project
            .provider
            .title_exclusions()
            .iter()
            .any(|exclusion| title_lower.contains(&exclusion.to_lowercase()))
        {
            return None;
        }
        let markers = project.provider.product_title_markers();
        if markers.is_empty()
            || !markers
                .iter()
                .any(|marker| title_lower.contains(&marker.to_lowercase()))
        {
            return None;
        }
    }

    let title_path = title.replace('\\', "/");
    let project_path = project.path.replace('\\', "/");
    let (title_path_match, project_path_match) = if looks_like_windows_path(&project.path) {
        (title_path.to_lowercase(), project_path.to_lowercase())
    } else {
        (title_path, project_path)
    };
    if title_contains_path(&title_path_match, &project_path_match) {
        return Some(100);
    }

    let name = project.name.to_lowercase();
    if marker_family {
        return title_contains_project_name(&title_lower, &name).then_some(90);
    }
    let segments = split_title_segments(title);
    let raw_candidate = match project.provider.family {
        IdeFamily::VSCode => project.provider.vscode_project_segment(&segments)?,
        IdeFamily::JetBrains => segments.first().copied()?,
        IdeFamily::Zed | IdeFamily::Sublime => return None,
    };
    let segment = raw_candidate.trim().to_lowercase();
    if segment == name {
        Some(90)
    } else if let Some(rest) = segment.strip_prefix(&name)
        && rest
            .chars()
            .next()
            .is_some_and(|character| matches!(character, ' ' | '[' | '(' | '{'))
    {
        Some(80)
    } else {
        None
    }
}

fn has_remote_marker(title_lower: &str) -> bool {
    REMOTE_TITLE_MARKERS
        .iter()
        .any(|marker| title_lower.contains(marker))
}

fn title_contains_project_name(title_lower: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut offset = 0usize;
    while let Some(relative) = title_lower[offset..].find(name) {
        let start = offset + relative;
        let end = start + name.len();
        let before_ok = title_lower[..start]
            .chars()
            .next_back()
            .is_none_or(|character| !is_title_continuation(character));
        let after_ok = title_lower[end..]
            .chars()
            .next()
            .is_none_or(|character| !is_title_continuation(character));
        if before_ok && after_ok {
            return true;
        }
        offset = end;
    }
    false
}

fn is_title_continuation(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-')
}

fn title_contains_path(title_path: &str, project_path: &str) -> bool {
    if project_path.is_empty() {
        return false;
    }
    let mut offset = 0usize;
    while let Some(relative) = title_path[offset..].find(project_path) {
        let start = offset + relative;
        let end = start + project_path.len();
        let before_ok = title_path[..start]
            .chars()
            .next_back()
            .is_none_or(|character| !is_path_continuation(character));
        let after_ok = title_path[end..]
            .chars()
            .next()
            .is_none_or(|character| !is_path_continuation(character));
        if before_ok && after_ok {
            return true;
        }
        offset = end;
    }
    false
}

fn is_path_continuation(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '.')
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashMap};

    use pipit_plugin_sdk::host::FileEntry;

    use super::*;
    use crate::providers::provider_by_id;

    #[derive(Default)]
    struct FakeCalls {
        focused: Vec<(i64, String)>,
        spawned: Vec<(String, Vec<String>)>,
    }

    #[derive(Default)]
    struct FakeHost {
        windows: Vec<WindowInfo>,
        settings: HashMap<String, String>,
        fail_focus: bool,
        fail_spawn: Vec<String>,
        metadata: HashMap<String, EntryMetadata>,
        calls: RefCell<FakeCalls>,
    }

    impl ProjectHost for FakeHost {
        fn read_file(&self, _path: &str) -> Result<Vec<u8>, String> {
            Err("unexpected read".to_owned())
        }

        fn metadata(&self, path: &str) -> EntryMetadata {
            if let Some(metadata) = self.metadata.get(path) {
                return *metadata;
            }
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".code-workspace") || lower.ends_with(".sublime-project") {
                EntryMetadata::File { len: 64 }
            } else {
                EntryMetadata::Directory
            }
        }

        fn list_files(&self, _path: &str) -> Result<Vec<FileEntry>, String> {
            Err("unexpected listing".to_owned())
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

    fn window(hwnd: i64, process: &str, title: &str) -> WindowInfo {
        WindowInfo {
            hwnd,
            title: title.to_owned(),
            process_name: process.to_owned(),
            pid: 7,
        }
    }

    #[test]
    fn vscode_title_matching_is_provider_scoped() {
        let vscode = project("vscode", "pipit", r"D:\code\pipit");
        assert_eq!(
            window_match_score(&vscode, "main.rs - pipit - Visual Studio Code"),
            Some(90)
        );
        assert_eq!(window_match_score(&vscode, "pipit - Code"), Some(90));
        assert_eq!(
            window_match_score(&vscode, "pipit - another-project - Visual Studio Code"),
            None
        );
        assert_eq!(
            window_match_score(&vscode, "main.rs - pipit - Visual Studio Code - Insiders"),
            None
        );
        assert_eq!(
            window_match_score(&vscode, "main.rs - pipit - VSCodium"),
            None
        );

        let insiders = project("vscode-insiders", "pipit", r"D:\code\pipit");
        assert_eq!(
            window_match_score(&insiders, "main.rs - pipit - Visual Studio Code - Insiders"),
            Some(90)
        );
        assert_eq!(
            window_match_score(&insiders, "pipit - Code - Insiders"),
            Some(90)
        );
        assert_eq!(
            window_match_score(&insiders, "main.rs - pipit - Visual Studio Code"),
            None
        );
        assert_eq!(
            window_match_score(&insiders, "main.rs - pipit - VSCodium"),
            None
        );

        let vscodium = project("vscodium", "pipit", r"D:\code\pipit");
        assert_eq!(
            window_match_score(&vscodium, "main.rs - pipit - VSCodium"),
            Some(90)
        );
        assert_eq!(
            window_match_score(&vscodium, "main.rs - pipit - Visual Studio Code"),
            None
        );
        assert_eq!(
            window_match_score(&vscodium, "main.rs - pipit - Visual Studio Code - Insiders"),
            None
        );
    }

    #[test]
    fn jetbrains_title_matching_uses_first_segment_or_full_path() {
        let idea = project("idea", "shop", r"D:\work\shop");
        assert_eq!(window_match_score(&idea, "shop – Main.java"), Some(90));
        assert_eq!(window_match_score(&idea, "Main.java – shop"), None);
        assert_eq!(window_match_score(&idea, "shop2 – Main.java"), None);
        assert_eq!(
            window_match_score(&idea, r"D:\work\shop – Main.java"),
            Some(100)
        );
        assert_eq!(
            window_match_score(&idea, "shop [work] – Main.java"),
            Some(80)
        );

        let pycharm = project("pycharm", "shop", r"D:\work\shop");
        assert_eq!(window_match_score(&pycharm, "shop – main.py"), Some(90));
    }

    #[test]
    fn remote_wsl_and_dev_container_titles_are_skipped() {
        let vscode = project("vscode", "pipit", r"D:\code\pipit");
        for title in [
            "pipit [SSH: devbox] - Visual Studio Code",
            "pipit [WSL: Ubuntu] - Visual Studio Code",
            "pipit [Dev Container: rust] - Visual Studio Code",
            r"D:\code\pipit [SSH: devbox] - Visual Studio Code",
            "pipit [Remote: ssh] - Visual Studio Code",
        ] {
            assert_eq!(window_match_score(&vscode, title), None, "{title}");
        }
    }

    #[test]
    fn path_matching_respects_path_boundaries() {
        let vscode = project("vscode", "pipit", r"D:\code\pipit");
        assert_eq!(
            window_match_score(&vscode, r"main.rs - D:\code\pipit - Visual Studio Code"),
            Some(100)
        );
        assert_eq!(
            window_match_score(&vscode, r"D:\code\pipit2 - Visual Studio Code"),
            None
        );
    }

    #[test]
    fn unique_highest_score_window_is_focused() {
        let host = FakeHost {
            windows: vec![
                window(1, "Code.exe", "main.rs - pipit - Visual Studio Code"),
                window(
                    2,
                    "Code.exe",
                    r"main.rs - D:\code\pipit - Visual Studio Code",
                ),
            ],
            ..FakeHost::default()
        };
        let project = project("vscode", "pipit", r"D:\code\pipit");
        let status = open_project(&project, &host).expect("focus project");
        assert!(status.contains("已切换"));
        let calls = host.calls.borrow();
        assert_eq!(calls.focused.len(), 1);
        assert_eq!(calls.focused[0].0, 2);
        assert!(calls.spawned.is_empty());
    }

    #[test]
    fn tied_windows_do_not_focus_and_fall_back_to_launch() {
        let host = FakeHost {
            windows: vec![
                window(1, "Code.exe", "main.rs - pipit - Visual Studio Code"),
                window(2, "Code.exe", "lib.rs - pipit - Visual Studio Code"),
            ],
            ..FakeHost::default()
        };
        let project = project("vscode", "pipit", r"D:\code\pipit");
        let status = open_project(&project, &host).expect("launch project");
        assert!(status.contains("已用"));
        let calls = host.calls.borrow();
        assert!(calls.focused.is_empty());
        assert_eq!(calls.spawned.len(), 1);
        assert_eq!(calls.spawned[0].0, "code");
    }

    #[test]
    fn provider_process_mismatch_does_not_focus() {
        let host = FakeHost {
            windows: vec![window(
                1,
                "Code - Insiders.exe",
                "pipit - Visual Studio Code",
            )],
            ..FakeHost::default()
        };
        let vscode = project("vscode", "pipit", r"D:\code\pipit");
        open_project(&vscode, &host).expect("launch vscode");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned[0].0, "code");

        let host = FakeHost {
            windows: vec![window(2, "idea64.exe", "shop – main.py")],
            ..FakeHost::default()
        };
        let pycharm = project("pycharm", "shop", r"D:\work\shop");
        open_project(&pycharm, &host).expect("launch pycharm");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned[0].0, "pycharm");
    }

    #[test]
    fn focus_failure_falls_back_to_launch() {
        let host = FakeHost {
            windows: vec![window(
                42,
                "Visual Studio Code",
                "main.rs - pipit - Visual Studio Code",
            )],
            fail_focus: true,
            ..FakeHost::default()
        };
        let project = project("vscode", "pipit", r"D:\code\pipit");
        let status = open_project(&project, &host).expect("launch after focus failure");
        assert!(status.contains("已用"));
        let calls = host.calls.borrow();
        assert_eq!(calls.focused.len(), 1);
        assert_eq!(calls.spawned.len(), 1);
        assert_eq!(calls.spawned[0].0, "code");
    }

    #[test]
    fn remote_window_titles_fall_back_to_launch() {
        let host = FakeHost {
            windows: vec![window(
                7,
                "Code.exe",
                "pipit [WSL: Ubuntu] - Visual Studio Code",
            )],
            ..FakeHost::default()
        };
        let project = project("vscode", "pipit", r"D:\code\pipit");
        open_project(&project, &host).expect("launch remote project");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned.len(), 1);
    }

    #[test]
    fn first_candidate_failure_falls_back_to_second() {
        let expected = if cfg!(windows) {
            vec!["idea", "idea64"]
        } else {
            vec!["idea64", "idea"]
        };
        let host = FakeHost {
            settings: if cfg!(windows) {
                HashMap::new()
            } else {
                HashMap::from([(IDEA_PROGRAM_SETTING.to_owned(), "idea64".to_owned())])
            },
            fail_spawn: vec![expected[0].to_owned()],
            ..FakeHost::default()
        };
        let project = project("idea", "shop", r"D:\work\shop");
        open_project(&project, &host).expect("launch IDEA with fallback");
        let calls = host.calls.borrow();
        assert_eq!(
            calls
                .spawned
                .iter()
                .map(|(p, _)| p.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        for (_, args) in &calls.spawned {
            assert_eq!(args, &vec![r"D:\work\shop".to_owned()]);
        }
    }

    #[test]
    fn all_candidates_failing_returns_the_last_error() {
        let candidates = provider_by_id("idea")
            .unwrap()
            .programs_for_platform(cfg!(windows))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let host = FakeHost {
            fail_spawn: candidates.clone(),
            ..FakeHost::default()
        };
        let project = project("idea", "shop", r"D:\work\shop");
        let error = open_project(&project, &host).expect_err("launch failure");
        assert!(error.contains("IntelliJ IDEA"), "{error}");
        assert!(error.contains(&candidates.join(", ")), "{error}");
        assert!(
            error.contains(&format!("cannot spawn {}", candidates.last().unwrap())),
            "{error}"
        );
        assert!(
            error.contains("请在 JetBrains Toolbox 启用 Shell scripts"),
            "{error}"
        );
        assert_eq!(host.calls.borrow().spawned.len(), candidates.len());
    }

    #[test]
    fn launch_failures_include_provider_and_candidates_with_jetbrains_hint_only() {
        let vscodium = provider_by_id("vscodium").unwrap();
        let host = FakeHost {
            fail_spawn: vec!["codium".to_owned()],
            ..FakeHost::default()
        };
        let error = open_project(&project("vscodium", "shop", r"D:\work\shop"), &host)
            .expect_err("vscodium failure");
        let candidates = vscodium.programs_for_platform(cfg!(windows)).join(", ");
        assert!(error.contains("VSCodium"), "{error}");
        assert!(error.contains(&candidates), "{error}");
        assert!(error.contains("cannot spawn codium"), "{error}");
        assert!(!error.contains("Toolbox"), "{error}");

        let pycharm = provider_by_id("pycharm").unwrap();
        let candidates = pycharm
            .programs_for_platform(cfg!(windows))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let host = FakeHost {
            fail_spawn: candidates.clone(),
            ..FakeHost::default()
        };
        let error = open_project(&project("pycharm", "shop", r"D:\work\shop"), &host)
            .expect_err("pycharm failure");
        assert!(error.contains("PyCharm"), "{error}");
        assert!(error.contains(&candidates.join(", ")), "{error}");
        assert!(
            error.contains("请在 JetBrains Toolbox 启用 Shell scripts"),
            "{error}"
        );
        assert_eq!(host.calls.borrow().spawned.len(), candidates.len());

        let idea = provider_by_id("idea").unwrap();
        let error = resolve_launch_programs(idea, None, Some("ideace"), true)
            .expect_err("invalid idea setting");
        assert!(error.contains("IntelliJ IDEA"), "{error}");
        assert!(error.contains("idea, idea64"), "{error}");
        assert!(
            error.contains("请在 JetBrains Toolbox 启用 Shell scripts"),
            "{error}"
        );

        let insiders = provider_by_id("vscode-insiders").unwrap();
        let error = resolve_launch_programs(insiders, Some("sublime"), None, true)
            .expect_err("invalid vscode setting");
        assert!(error.contains("VS Code Insiders"), "{error}");
        assert!(error.contains("code-insiders"), "{error}");
        assert!(!error.contains("Toolbox"), "{error}");
    }

    #[test]
    fn structured_argv_passes_only_the_project_path() {
        let host = FakeHost::default();
        let path = r"D:\My Projects\a & b (1)";
        let project = project("vscode", "a & b (1)", path);
        open_project(&project, &host).expect("launch with spaces");
        let calls = host.calls.borrow();
        assert_eq!(calls.spawned.len(), 1);
        assert_eq!(calls.spawned[0].0, "code");
        assert_eq!(calls.spawned[0].1, vec![path.to_owned()]);
    }

    #[test]
    fn legacy_vscode_program_setting_keeps_existing_values() {
        let vscode = provider_by_id("vscode").unwrap();
        let vscodium = provider_by_id("vscodium").unwrap();
        let insiders = provider_by_id("vscode-insiders").unwrap();

        assert_eq!(
            resolve_launch_programs(vscode, None, None, true).unwrap(),
            ["code"]
        );
        assert_eq!(
            resolve_launch_programs(vscode, Some(""), None, true).unwrap(),
            ["code"]
        );
        assert_eq!(
            resolve_launch_programs(vscode, Some("auto"), None, true).unwrap(),
            ["code"]
        );
        assert_eq!(
            resolve_launch_programs(vscode, Some("code-insiders"), None, true).unwrap(),
            ["code-insiders"]
        );
        assert_eq!(
            resolve_launch_programs(vscode, Some("codium"), None, true).unwrap(),
            ["codium"]
        );
        assert_eq!(
            resolve_launch_programs(vscodium, None, None, true).unwrap(),
            ["codium"]
        );
        assert_eq!(
            resolve_launch_programs(vscodium, Some("auto"), None, true).unwrap(),
            ["codium"]
        );
        assert_eq!(
            resolve_launch_programs(insiders, Some("auto"), None, true).unwrap(),
            ["code-insiders"]
        );
        assert_eq!(
            resolve_launch_programs(vscodium, Some("code"), None, true).unwrap(),
            ["code"]
        );
        assert!(resolve_launch_programs(vscode, Some("sublime"), None, true).is_err());
    }

    #[test]
    fn legacy_idea_program_setting_only_affects_the_idea_provider() {
        let idea = provider_by_id("idea").unwrap();
        let pycharm = provider_by_id("pycharm").unwrap();

        assert_eq!(
            resolve_launch_programs(idea, None, None, true).unwrap(),
            ["idea", "idea64"]
        );
        assert_eq!(
            resolve_launch_programs(idea, None, Some("idea"), true).unwrap(),
            ["idea", "idea64"]
        );
        assert_eq!(
            resolve_launch_programs(idea, None, Some("idea64"), true).unwrap(),
            ["idea64", "idea"]
        );
        assert_eq!(
            resolve_launch_programs(idea, None, Some("auto"), true).unwrap(),
            ["idea", "idea64"]
        );
        assert_eq!(
            resolve_launch_programs(idea, None, Some("idea64"), false).unwrap(),
            ["idea64", "idea"]
        );
        assert_eq!(
            resolve_launch_programs(idea, None, Some("auto"), false).unwrap(),
            ["idea"]
        );
        assert!(resolve_launch_programs(idea, None, Some("ideace"), true).is_err());

        assert_eq!(
            resolve_launch_programs(pycharm, Some("code"), None, true).unwrap(),
            ["pycharm", "pycharm64"]
        );
        assert_eq!(
            resolve_launch_programs(pycharm, None, Some("idea64"), true).unwrap(),
            ["pycharm", "pycharm64"]
        );
        assert_eq!(
            resolve_launch_programs(pycharm, None, Some("bogus"), true).unwrap(),
            ["pycharm", "pycharm64"]
        );
        assert_eq!(
            resolve_launch_programs(pycharm, None, Some("idea64"), false).unwrap(),
            ["pycharm"]
        );
        let webstorm = provider_by_id("webstorm").unwrap();
        assert_eq!(
            resolve_launch_programs(webstorm, None, Some("idea64"), true).unwrap(),
            ["webstorm", "webstorm64"]
        );
        assert_eq!(
            resolve_launch_programs(webstorm, None, Some("idea64"), false).unwrap(),
            ["webstorm"]
        );
    }

    #[test]
    fn open_project_applies_legacy_settings() {
        let host = FakeHost {
            settings: HashMap::from([("vscode_program".to_owned(), "code-insiders".to_owned())]),
            ..FakeHost::default()
        };
        open_project(&project("vscode", "pipit", r"D:\code\pipit"), &host).expect("open");
        assert_eq!(host.calls.borrow().spawned[0].0, "code-insiders");

        let host = FakeHost {
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        open_project(&project("idea", "shop", r"D:\work\shop"), &host).expect("open");
        assert_eq!(host.calls.borrow().spawned[0].0, "idea64");

        let host = FakeHost {
            settings: HashMap::from([("idea_program".to_owned(), "idea64".to_owned())]),
            ..FakeHost::default()
        };
        open_project(&project("pycharm", "shop", r"D:\work\shop"), &host).expect("open");
        assert_eq!(host.calls.borrow().spawned[0].0, "pycharm");
    }

    #[test]
    fn recognizes_macos_ide_application_names() {
        assert!(
            provider_by_id("vscode")
                .unwrap()
                .process_matches("Visual Studio Code")
        );
        assert!(
            provider_by_id("vscode-insiders")
                .unwrap()
                .process_matches("Visual Studio Code - Insiders")
        );
        assert!(
            provider_by_id("vscodium")
                .unwrap()
                .process_matches("VSCodium")
        );
        assert!(
            provider_by_id("idea")
                .unwrap()
                .process_matches("IntelliJ IDEA")
        );
        assert!(
            provider_by_id("idea")
                .unwrap()
                .process_matches("IntelliJ IDEA CE")
        );
        assert!(
            provider_by_id("pycharm")
                .unwrap()
                .process_matches("PyCharm CE")
        );
        assert!(!provider_by_id("vscode").unwrap().process_matches("Safari"));
    }

    #[test]
    fn posix_title_path_matching_preserves_case_while_windows_ignores_it() {
        let mac_project = project("vscode", "App", "/Users/alice/App");
        assert_eq!(
            window_match_score(
                &mac_project,
                "main.rs - /Users/alice/App - Visual Studio Code"
            ),
            Some(100)
        );
        assert_eq!(
            window_match_score(
                &mac_project,
                "main.rs - /Users/alice/app - Visual Studio Code"
            ),
            None
        );

        let windows_project = project("vscode", "App", r"D:\work\App");
        assert_eq!(
            window_match_score(
                &windows_project,
                r"main.rs - d:\work\app - Visual Studio Code"
            ),
            Some(100)
        );
    }

    #[test]
    fn zed_and_sublime_launch_arguments_use_structured_argv() {
        let zed = provider_by_id("zed").unwrap();
        let sublime = provider_by_id("sublime").unwrap();
        let path = r"D:\My Projects\a & b (1)";
        assert_eq!(
            launch_arguments(zed, ProjectEntryKind::Directory, path, true),
            [path]
        );
        assert_eq!(
            launch_arguments(zed, ProjectEntryKind::Directory, path, false),
            ["--stable", path]
        );
        assert_eq!(
            launch_arguments(sublime, ProjectEntryKind::Directory, path, true),
            [path]
        );
        assert_eq!(
            launch_arguments(sublime, ProjectEntryKind::Directory, path, false),
            [path]
        );
        let project_file = r"D:\work\demo.sublime-project";
        assert_eq!(
            launch_arguments(
                sublime,
                ProjectEntryKind::SublimeProject,
                project_file,
                true
            ),
            ["--project", project_file]
        );
        assert_eq!(
            launch_arguments(
                sublime,
                ProjectEntryKind::SublimeProject,
                project_file,
                false
            ),
            ["--project", project_file]
        );
        assert_eq!(
            resolve_launch_programs(zed, Some("code"), Some("idea64"), true).unwrap(),
            ["zed"]
        );
        assert_eq!(
            resolve_launch_programs(sublime, Some("code"), Some("idea64"), false).unwrap(),
            ["subl"]
        );
    }

    #[test]
    fn zed_and_sublime_window_matching_requires_product_marker_and_project_stem() {
        let zed = project("zed", "shop", r"D:\work\shop");
        assert_eq!(window_match_score(&zed, "shop — Zed"), Some(90));
        assert_eq!(window_match_score(&zed, r"D:\work\shop — Zed"), Some(100));
        assert_eq!(window_match_score(&zed, "shop2 — Zed"), None);
        assert_eq!(window_match_score(&zed, "shop-old — Zed"), None);
        assert_eq!(window_match_score(&zed, "shop — Zed Preview"), None);
        assert_eq!(window_match_score(&zed, "shop — Zed Dev"), None);
        assert_eq!(window_match_score(&zed, "shop — other editor"), None);
        assert_eq!(window_match_score(&zed, "other — Zed"), None);
        assert_eq!(window_match_score(&zed, r"D:\work\shop"), None);

        let sublime = project("sublime", "shop", r"D:\work\shop");
        assert_eq!(
            window_match_score(&sublime, "shop - Sublime Text"),
            Some(90)
        );
        assert_eq!(window_match_score(&sublime, "other - Sublime Text"), None);
        assert_eq!(window_match_score(&sublime, "shop - Atom"), None);
        assert_eq!(window_match_score(&sublime, "shop2 - Sublime Text"), None);

        let mut project_file = project("sublime", "demo", r"D:\work\demo.sublime-project");
        project_file.name = crate::scan::project_name(&project_file.path).unwrap();
        assert_eq!(project_file.name, "demo");
        assert_eq!(
            window_match_score(&project_file, "demo.sublime-project - Sublime Text"),
            Some(90)
        );
    }

    #[test]
    fn zed_and_sublime_focus_only_unique_identifiable_windows() {
        let zed = project("zed", "shop", r"D:\work\shop");
        let host = FakeHost {
            windows: vec![window(
                51,
                if cfg!(windows) { "zed.exe" } else { "Zed" },
                "shop — Zed",
            )],
            ..FakeHost::default()
        };
        let status = open_project(&zed, &host).expect("focus zed");
        assert!(status.contains("已切换"), "{status}");
        assert_eq!(host.calls.borrow().focused.len(), 1);
        assert!(host.calls.borrow().spawned.is_empty());

        let host = FakeHost {
            windows: vec![window(
                52,
                if cfg!(windows) { "zed.exe" } else { "Zed" },
                "shop — Zed Preview",
            )],
            ..FakeHost::default()
        };
        let status = open_project(&zed, &host).expect("launch zed preview fallback");
        assert!(status.contains("已用"), "{status}");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned[0].0, "zed");

        let host = FakeHost {
            windows: vec![
                window(53, "zed.exe", "shop — Zed"),
                window(54, "zed.exe", "shop — Zed"),
            ],
            ..FakeHost::default()
        };
        open_project(&zed, &host).expect("launch tied zed");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned.len(), 1);

        let sublime = project("sublime", "shop", r"D:\work\shop");
        let host = FakeHost {
            windows: vec![window(
                55,
                if cfg!(windows) {
                    "sublime_text.exe"
                } else {
                    "Sublime Text"
                },
                "shop - Sublime Text",
            )],
            ..FakeHost::default()
        };
        let status = open_project(&sublime, &host).expect("focus sublime");
        assert!(status.contains("已切换"), "{status}");
        assert_eq!(host.calls.borrow().focused.len(), 1);
        assert!(host.calls.borrow().spawned.is_empty());

        let host = FakeHost {
            windows: vec![window(56, "code.exe", "shop - Sublime Text")],
            ..FakeHost::default()
        };
        open_project(&sublime, &host).expect("launch sublime wrong process");
        assert!(host.calls.borrow().focused.is_empty());
        assert_eq!(host.calls.borrow().spawned[0].0, "subl");
    }

    #[test]
    fn zed_and_sublime_failures_hint_cli_install_without_leaking_path() {
        let secret_path = r"D:\secret\workspace\shop";
        for (provider_id, expected_program, hint) in
            [("zed", "zed", "Zed 官方 CLI"), ("sublime", "subl", "subl")]
        {
            let host = FakeHost {
                fail_spawn: vec![expected_program.to_owned()],
                ..FakeHost::default()
            };
            let error = open_project(&project(provider_id, "shop", secret_path), &host)
                .expect_err("launch failure");
            assert!(
                error.contains(provider_by_id(provider_id).unwrap().label),
                "{error}"
            );
            assert!(error.contains(expected_program), "{error}");
            assert!(error.contains(hint), "{error}");
            assert!(!error.contains(secret_path), "{error}");
            assert!(!error.contains("secret"), "{error}");
        }
    }

    #[test]
    fn open_project_rechecks_existence_and_kind_before_launch_or_focus() {
        let secret_path = r"D:\secret\shop";
        let host = FakeHost {
            metadata: HashMap::from([(secret_path.to_owned(), EntryMetadata::Missing)]),
            windows: vec![window(61, "code.exe", "shop - Visual Studio Code")],
            ..FakeHost::default()
        };
        let error = open_project(&project("vscode", "shop", secret_path), &host)
            .expect_err("missing project");
        assert!(error.contains("不存在"), "{error}");
        assert!(!error.contains(secret_path), "{error}");
        assert!(host.calls.borrow().focused.is_empty());
        assert!(host.calls.borrow().spawned.is_empty());

        let host = FakeHost {
            metadata: HashMap::from([(secret_path.to_owned(), EntryMetadata::File { len: 4 })]),
            ..FakeHost::default()
        };
        let error = open_project(&project("vscode", "shop", secret_path), &host)
            .expect_err("directory candidate became file");
        assert!(error.contains("不存在或类型不匹配"), "{error}");
        assert!(host.calls.borrow().focused.is_empty());
        assert!(host.calls.borrow().spawned.is_empty());

        let project_path = r"D:\secret\demo.sublime-project";
        let host = FakeHost {
            metadata: HashMap::from([(project_path.to_owned(), EntryMetadata::Directory)]),
            ..FakeHost::default()
        };
        let error = open_project(&project("sublime", "demo", project_path), &host)
            .expect_err("project file candidate became directory");
        assert!(error.contains("不存在或类型不匹配"), "{error}");
        assert!(host.calls.borrow().spawned.is_empty());
    }
}
