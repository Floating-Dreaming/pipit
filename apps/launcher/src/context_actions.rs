//! Host-owned context targets and plugin context action selection.
//!
//! Targets only exist for host file/folder results. Plugin results, apps,
//! URLs, commands, windows, and processes never receive a target. Context
//! actions are collected from already parsed enabled native/WASM plugins when
//! the action panel opens; ordinary search and pagination never call workers.

use std::path::Path;

use crate::plugin_packages::{
    ContextActionPlatform, ContextActionTargetKind, InstalledPlugin, PluginContextActionSpec,
    PluginPermissions, PluginRuntime, plugin_visual,
};
use pipit_protocol::context_action::{
    ContextActionArgument, ContextActionSelection, ContextActionTarget, is_valid_context_source,
};

pub const HOST_SOURCE_FILES: &str = "host.files";
pub const HOST_SOURCE_PATH: &str = "host.path";
pub const MAX_HOST_CONTEXT_PATH_BYTES: usize = 2048;
pub const MAX_CONTEXT_ACTIONS: usize = 24;
pub const ACTION_PANEL_SINGLE_PAGE_LIMIT: usize = 9;
pub const ACTION_PANEL_PAGE_SIZE: usize = 8;
pub const CONTEXT_ACTION_STALE_MESSAGE: &str = "目标或插件已变化，请重试";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostContextKind {
    File,
    Folder,
}

impl HostContextKind {
    pub const fn context_kind(self) -> ContextActionTargetKind {
        match self {
            Self::File => ContextActionTargetKind::File,
            Self::Folder => ContextActionTargetKind::Folder,
        }
    }
}

/// Strictly validated host-owned file/folder target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostContextTarget {
    pub result_key: u64,
    pub path: String,
    pub kind: HostContextKind,
    pub source: String,
}

impl HostContextTarget {
    pub fn new(
        result_key: u64,
        path: impl AsRef<Path>,
        kind: HostContextKind,
        source: &str,
    ) -> Option<Self> {
        let raw = path.as_ref().to_str()?;
        if !validate_host_context_path(raw) || !is_valid_context_source(source) {
            return None;
        }
        Some(Self {
            result_key,
            path: raw.to_owned(),
            kind,
            source: source.to_owned(),
        })
    }
}

/// Validates a host context path: non-empty UTF-8, absolute, bounded, no
/// control characters, and no `..` components.
pub fn validate_host_context_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > MAX_HOST_CONTEXT_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return false;
    }
    Path::new(path).is_absolute()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextActionSnapshot {
    pub result_key: u64,
    pub target: HostContextTarget,
    pub plugin_id: String,
    pub plugin_name: String,
    pub plugin_version: String,
    pub plugin_permissions: PluginPermissions,
    pub action: PluginContextActionSpec,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextActionChoice {
    pub snapshot: ContextActionSnapshot,
    pub icon_kind: String,
    pub icon_text: String,
    pub accent: u8,
}

pub fn current_context_platform() -> Option<ContextActionPlatform> {
    #[cfg(windows)]
    {
        Some(ContextActionPlatform::Windows)
    }
    #[cfg(target_os = "macos")]
    {
        Some(ContextActionPlatform::Macos)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// Collects enabled native/WASM context actions for one host target.
/// Results are filtered by target kind and platform, sorted by
/// `priority DESC, plugin_id ASC, action_id ASC`, and bounded to 24.
pub fn collect_context_actions(
    target: &HostContextTarget,
    installed_plugins: &[InstalledPlugin],
    platform: ContextActionPlatform,
) -> Vec<ContextActionChoice> {
    if !validate_host_context_path(&target.path) || !is_valid_context_source(&target.source) {
        return Vec::new();
    }
    let target_kind = target.kind.context_kind();
    let mut choices = Vec::new();
    for installed in installed_plugins {
        if !installed.enabled
            || !matches!(
                installed.package.runtime,
                PluginRuntime::Native | PluginRuntime::Wasm
            )
            || installed.package.context_actions.is_empty()
        {
            continue;
        }
        let (icon_kind, icon_text, accent) = plugin_visual(&installed.package);
        for action in &installed.package.context_actions {
            if !action.targets.contains(&target_kind) || !action.platforms.contains(&platform) {
                continue;
            }
            choices.push(ContextActionChoice {
                snapshot: ContextActionSnapshot {
                    result_key: target.result_key,
                    target: target.clone(),
                    plugin_id: installed.package.id.clone(),
                    plugin_name: installed.package.name.clone(),
                    plugin_version: installed.package.version.clone(),
                    plugin_permissions: installed.package.permissions.clone(),
                    action: action.clone(),
                    command: action.command.clone(),
                },
                icon_kind: icon_kind.clone(),
                icon_text: icon_text.clone(),
                accent,
            });
        }
    }
    choices.sort_by(|left, right| {
        right
            .snapshot
            .action
            .priority
            .cmp(&left.snapshot.action.priority)
            .then_with(|| left.snapshot.plugin_id.cmp(&right.snapshot.plugin_id))
            .then_with(|| left.snapshot.action.id.cmp(&right.snapshot.action.id))
    });
    choices.truncate(MAX_CONTEXT_ACTIONS);
    choices
}

pub fn collect_context_actions_for_host(
    target: &HostContextTarget,
    installed_plugins: &[InstalledPlugin],
) -> Vec<ContextActionChoice> {
    let Some(platform) = current_context_platform() else {
        return Vec::new();
    };
    collect_context_actions(target, installed_plugins, platform)
}

/// Revalidates a captured snapshot against the current selection, target, and
/// installed plugin list before execution. Returns the current plugin on
/// success.
pub fn validate_context_action_snapshot(
    snapshot: &ContextActionSnapshot,
    current_selected_key: Option<u64>,
    current_target: Option<&HostContextTarget>,
    installed_plugins: &[InstalledPlugin],
    platform: Option<ContextActionPlatform>,
) -> Result<InstalledPlugin, String> {
    if current_selected_key != Some(snapshot.result_key)
        || snapshot.target.result_key != snapshot.result_key
    {
        return Err("selected result changed".to_owned());
    }
    let Some(current_target) = current_target else {
        return Err("context target is no longer available".to_owned());
    };
    if current_target != &snapshot.target {
        return Err("context target changed".to_owned());
    }
    if !validate_host_context_path(&snapshot.target.path)
        || !is_valid_context_source(&snapshot.target.source)
    {
        return Err("context target is invalid".to_owned());
    }
    let Some(platform) = platform else {
        return Err("context actions are unavailable on this platform".to_owned());
    };
    if snapshot.command != snapshot.action.command {
        return Err("context action command changed".to_owned());
    }
    if !snapshot
        .action
        .targets
        .contains(&snapshot.target.kind.context_kind())
        || !snapshot.action.platforms.contains(&platform)
    {
        return Err("context action no longer matches this target".to_owned());
    }

    let Some(plugin) = installed_plugins
        .iter()
        .find(|plugin| plugin.package.id == snapshot.plugin_id)
    else {
        return Err("plugin is no longer installed".to_owned());
    };
    if !plugin.enabled {
        return Err("plugin is disabled".to_owned());
    }
    if !matches!(
        plugin.package.runtime,
        PluginRuntime::Native | PluginRuntime::Wasm
    ) {
        return Err("plugin runtime cannot execute context actions".to_owned());
    }
    if plugin.package.version != snapshot.plugin_version {
        return Err("plugin version changed".to_owned());
    }
    if plugin.package.name != snapshot.plugin_name {
        return Err("plugin name changed".to_owned());
    }
    if plugin.package.permissions != snapshot.plugin_permissions {
        return Err("plugin permissions changed".to_owned());
    }
    let Some(action) = plugin
        .package
        .context_actions
        .iter()
        .find(|action| action.id == snapshot.action.id)
    else {
        return Err("context action declaration was removed".to_owned());
    };
    if action != &snapshot.action {
        return Err("context action declaration changed".to_owned());
    }
    Ok(plugin.clone())
}

/// Builds the fixed-schema context action argument for `ActionRequest.argument`.
pub fn build_context_action_argument(snapshot: &ContextActionSnapshot) -> Result<String, String> {
    if snapshot.target.result_key != snapshot.result_key {
        return Err("context target result key mismatch".to_owned());
    }
    if !validate_host_context_path(&snapshot.target.path) {
        return Err("context target path is invalid".to_owned());
    }
    if !is_valid_context_source(&snapshot.target.source) {
        return Err("context target source is invalid".to_owned());
    }
    if snapshot.command != snapshot.action.command {
        return Err("context action command mismatch".to_owned());
    }
    let argument = ContextActionArgument::new(
        snapshot.action.id.clone(),
        ContextActionTarget {
            kind: snapshot.target.kind.context_kind(),
            path: snapshot.target.path.clone(),
        },
        ContextActionSelection {
            item_key: snapshot.result_key.to_string(),
            source: snapshot.target.source.clone(),
        },
    );
    argument.encode_json()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionPagePlan {
    pub page: usize,
    pub total_pages: usize,
    pub start: usize,
    pub end: usize,
    pub has_previous: bool,
    pub remaining: usize,
}

/// One page shows every action when the total is at most 9; larger lists use
/// pages of 8 actual actions with "more" and "back" controls.
pub fn action_page_plan(total: usize, requested_page: usize) -> ActionPagePlan {
    if total <= ACTION_PANEL_SINGLE_PAGE_LIMIT {
        return ActionPagePlan {
            page: 0,
            total_pages: 1,
            start: 0,
            end: total,
            has_previous: false,
            remaining: 0,
        };
    }
    let total_pages = total.div_ceil(ACTION_PANEL_PAGE_SIZE);
    let page = requested_page.min(total_pages - 1);
    let start = page * ACTION_PANEL_PAGE_SIZE;
    let end = (start + ACTION_PANEL_PAGE_SIZE).min(total);
    ActionPagePlan {
        page,
        total_pages,
        start,
        end,
        has_previous: page > 0,
        remaining: total - end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_packages::{PluginContextActionSpec, parse_package};
    use pipit_protocol::context_action::ContextActionTargetKind;

    fn plugin_manifest(
        id: &str,
        name: &str,
        runtime: &str,
        actions: &[(&str, &str, &str, u8, &str, &str)],
    ) -> String {
        let mut manifest = format!(
            "PIPIT-PLUGIN-V4\n[plugin]\nid = {id}\nname = {name}\nversion = 1.0.0\nruntime = {runtime}\n"
        );
        for (action_id, label, command, priority, targets, platforms) in actions {
            manifest.push_str(&format!(
                "\n[context_action.{action_id}]\nlabel = {label}\ncommand = {command}\ntargets = {targets}\nplatforms = {platforms}\npriority = {priority}\n"
            ));
        }
        manifest
    }

    fn installed(
        id: &str,
        name: &str,
        actions: &[(&str, &str, &str, u8, &str, &str)],
    ) -> InstalledPlugin {
        InstalledPlugin {
            package: parse_package(&plugin_manifest(id, name, "native", actions))
                .expect("valid v4 manifest"),
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }
    }

    fn temp_target(kind: HostContextKind, source: &str) -> HostContextTarget {
        let path = std::env::temp_dir().join("pipit-context-action-target");
        HostContextTarget::new(42, &path, kind, source).expect("temporary directory is absolute")
    }

    #[test]
    fn host_targets_require_strict_absolute_utf8_paths_and_stable_sources() {
        let base = std::env::temp_dir().join("pipit-context/project");
        let valid = HostContextTarget::new(42, &base, HostContextKind::Folder, "host.files")
            .expect("valid folder target");
        assert_eq!(valid.result_key, 42);
        assert_eq!(valid.kind, HostContextKind::Folder);
        assert_eq!(valid.source, "host.files");
        assert_eq!(valid.path, base.to_string_lossy());

        assert!(HostContextTarget::new(1, "", HostContextKind::File, "host.files").is_none());
        assert!(
            HostContextTarget::new(1, "relative/path", HostContextKind::File, "host.files")
                .is_none()
        );
        let parent = format!(
            "{}{}..{}escape",
            base.display(),
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        );
        assert!(HostContextTarget::new(1, parent, HostContextKind::File, "host.files").is_none());
        let control = format!("{}bad\tname", base.display());
        assert!(HostContextTarget::new(1, control, HostContextKind::File, "host.files").is_none());
        let nul = format!("{}bad\0name", base.display());
        assert!(HostContextTarget::new(1, nul, HostContextKind::File, "host.files").is_none());
        let too_long = format!(
            "{}{}",
            base.display(),
            "a".repeat(MAX_HOST_CONTEXT_PATH_BYTES)
        );
        assert!(HostContextTarget::new(1, too_long, HostContextKind::File, "host.files").is_none());
        assert!(HostContextTarget::new(1, &base, HostContextKind::File, "host.Files").is_none());
        assert!(HostContextTarget::new(1, &base, HostContextKind::File, "host files").is_none());
        assert!(HostContextTarget::new(1, &base, HostContextKind::File, "").is_none());

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let non_utf8 = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/pipit-\xff"));
            assert!(
                HostContextTarget::new(1, non_utf8, HostContextKind::File, "host.files").is_none()
            );
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let wide: Vec<u16> = r"C:\pipit\".encode_utf16().chain([0xD800]).collect();
            let non_utf8 = std::path::PathBuf::from(std::ffi::OsString::from_wide(&wide));
            assert!(
                HostContextTarget::new(1, non_utf8, HostContextKind::File, "host.files").is_none()
            );
        }
    }

    #[test]
    fn collection_filters_runtime_enabled_target_and_platform() {
        let native = installed(
            "com.example.native",
            "Native Tool",
            &[
                (
                    "open_vscode",
                    "Open in VS Code",
                    "open",
                    80,
                    "file, folder",
                    "windows, macos",
                ),
                (
                    "copy_path",
                    "Copy Path",
                    "copy",
                    50,
                    "folder",
                    "windows, macos",
                ),
                ("win_only", "Windows Only", "win", 90, "folder", "windows"),
                ("mac_only", "Mac Only", "mac", 90, "folder", "macos"),
            ],
        );
        let wasm = installed(
            "com.example.wasm",
            "WASM Tool",
            &[(
                "open_wasm",
                "Open WASM",
                "open",
                50,
                "file",
                "windows, macos",
            )],
        );
        let mut disabled = installed(
            "com.example.disabled",
            "Disabled",
            &[(
                "open_disabled",
                "Disabled",
                "open",
                100,
                "file, folder",
                "windows, macos",
            )],
        );
        disabled.enabled = false;

        let mut declarative = installed("com.example.decl", "Declarative", &[]);
        declarative.package.runtime = PluginRuntime::Declarative;
        declarative
            .package
            .context_actions
            .push(PluginContextActionSpec {
                id: "open_decl".to_owned(),
                label: "Declarative".to_owned(),
                command: "open".to_owned(),
                targets: vec![
                    ContextActionTargetKind::File,
                    ContextActionTargetKind::Folder,
                ],
                platforms: vec![ContextActionPlatform::Windows, ContextActionPlatform::Macos],
                priority: 100,
            });

        let plugins = vec![native.clone(), wasm.clone(), disabled, declarative];
        let folder = temp_target(HostContextKind::Folder, HOST_SOURCE_FILES);
        let windows: Vec<_> =
            collect_context_actions(&folder, &plugins, ContextActionPlatform::Windows)
                .into_iter()
                .map(|choice| (choice.snapshot.plugin_id, choice.snapshot.action.id))
                .collect();
        assert_eq!(
            windows,
            vec![
                ("com.example.native".to_owned(), "win_only".to_owned()),
                ("com.example.native".to_owned(), "open_vscode".to_owned()),
                ("com.example.native".to_owned(), "copy_path".to_owned()),
            ]
        );
        let macos: Vec<_> =
            collect_context_actions(&folder, &plugins, ContextActionPlatform::Macos)
                .into_iter()
                .map(|choice| (choice.snapshot.plugin_id, choice.snapshot.action.id))
                .collect();
        assert_eq!(
            macos,
            vec![
                ("com.example.native".to_owned(), "mac_only".to_owned()),
                ("com.example.native".to_owned(), "open_vscode".to_owned()),
                ("com.example.native".to_owned(), "copy_path".to_owned()),
            ]
        );

        let file = temp_target(HostContextKind::File, HOST_SOURCE_PATH);
        let file_actions: Vec<_> =
            collect_context_actions(&file, &plugins, ContextActionPlatform::Windows)
                .into_iter()
                .map(|choice| (choice.snapshot.plugin_id, choice.snapshot.action.id))
                .collect();
        assert_eq!(
            file_actions,
            vec![
                ("com.example.native".to_owned(), "open_vscode".to_owned()),
                ("com.example.wasm".to_owned(), "open_wasm".to_owned()),
            ]
        );
    }

    #[test]
    fn collection_sorts_by_priority_plugin_and_action_then_caps_at_24() {
        let first = installed(
            "com.example.b",
            "B",
            &[
                ("zeta", "Zeta", "run", 50, "file", "windows"),
                ("alpha", "Alpha", "run", 50, "file", "windows"),
                ("top", "Top", "run", 90, "file", "windows"),
            ],
        );
        let second = installed(
            "com.example.a",
            "A",
            &[
                ("middle", "Middle", "run", 50, "file", "windows"),
                ("high", "High", "run", 80, "file", "windows"),
            ],
        );
        let target = temp_target(HostContextKind::File, HOST_SOURCE_FILES);
        let choices = collect_context_actions(
            &target,
            &[first.clone(), second.clone()],
            ContextActionPlatform::Windows,
        );
        let keys: Vec<_> = choices
            .iter()
            .map(|choice| {
                (
                    choice.snapshot.action.priority,
                    choice.snapshot.plugin_id.as_str(),
                    choice.snapshot.action.id.as_str(),
                )
            })
            .collect();
        assert_eq!(
            keys,
            vec![
                (90, "com.example.b", "top"),
                (80, "com.example.a", "high"),
                (50, "com.example.a", "middle"),
                (50, "com.example.b", "alpha"),
                (50, "com.example.b", "zeta"),
            ]
        );

        let mut many = Vec::new();
        for plugin_index in 0..2 {
            let id = format!("com.example.cap{plugin_index}");
            let actions = (0..16)
                .map(|index| {
                    (
                        format!("action{index:02}"),
                        format!("Action {index}"),
                        "run".to_owned(),
                        50u8,
                        "file".to_owned(),
                        "windows".to_owned(),
                    )
                })
                .collect::<Vec<_>>();
            let action_refs: Vec<_> = actions
                .iter()
                .map(|(a, b, c, d, e, f)| {
                    (
                        a.as_str(),
                        b.as_str(),
                        c.as_str(),
                        *d,
                        e.as_str(),
                        f.as_str(),
                    )
                })
                .collect();
            many.push(InstalledPlugin {
                package: parse_package(&plugin_manifest(&id, "Cap", "native", &action_refs))
                    .unwrap(),
                enabled: true,
                bundled: false,
                bundled_policy: None,
            });
        }
        let capped = collect_context_actions(&target, &many, ContextActionPlatform::Windows);
        assert_eq!(capped.len(), MAX_CONTEXT_ACTIONS);
        assert_eq!(
            capped.first().unwrap().snapshot.plugin_id,
            "com.example.cap0"
        );
        assert_eq!(capped.first().unwrap().snapshot.action.id, "action00");
        assert_eq!(
            capped.last().unwrap().snapshot.plugin_id,
            "com.example.cap1"
        );
        assert_eq!(capped.last().unwrap().snapshot.action.id, "action07");

        let disabled = InstalledPlugin {
            package: first.package,
            enabled: false,
            bundled: false,
            bundled_policy: None,
        };
        assert!(
            collect_context_actions(&target, &[disabled], ContextActionPlatform::Windows)
                .is_empty()
        );
    }

    #[test]
    fn snapshots_capture_plugin_metadata_and_reject_every_staleness_case() {
        let plugin = installed(
            "com.example.snap",
            "Snapshot Tool",
            &[(
                "open_vscode",
                "Open in VS Code",
                "open",
                80,
                "file, folder",
                "windows, macos",
            )],
        );
        let target = temp_target(HostContextKind::Folder, HOST_SOURCE_FILES);
        let choices = collect_context_actions(
            &target,
            std::slice::from_ref(&plugin),
            ContextActionPlatform::Windows,
        );
        assert_eq!(choices.len(), 1);
        let snapshot = choices[0].snapshot.clone();
        assert_eq!(snapshot.result_key, 42);
        assert_eq!(snapshot.target, target);
        assert_eq!(snapshot.plugin_id, "com.example.snap");
        assert_eq!(snapshot.plugin_name, "Snapshot Tool");
        assert_eq!(snapshot.plugin_version, "1.0.0");
        assert_eq!(snapshot.command, "open");
        assert_eq!(snapshot.action.id, "open_vscode");
        assert!(snapshot.plugin_permissions.is_empty());
        assert!(!choices[0].icon_kind.is_empty());
        assert!(!choices[0].icon_text.is_empty());

        let valid = validate_context_action_snapshot(
            &snapshot,
            Some(42),
            Some(&target),
            std::slice::from_ref(&plugin),
            Some(ContextActionPlatform::Windows),
        );
        assert_eq!(valid.unwrap().package.id, "com.example.snap");

        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(43),
                Some(&target),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                None,
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        let mut changed_target = target.clone();
        changed_target.path = std::env::temp_dir()
            .join("pipit-other-target")
            .to_string_lossy()
            .into_owned();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&changed_target),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        let mut changed_kind = target.clone();
        changed_kind.kind = HostContextKind::File;
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&changed_kind),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        let mut changed_source = target.clone();
        changed_source.source = HOST_SOURCE_PATH.to_owned();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&changed_source),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut disabled = plugin.clone();
        disabled.enabled = false;
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&disabled),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                &[],
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut version_changed = plugin.clone();
        version_changed.package.version = "1.0.1".to_owned();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&version_changed),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut name_changed = plugin.clone();
        name_changed.package.name = "Renamed Tool".to_owned();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&name_changed),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut permissions_changed = plugin.clone();
        permissions_changed.package.permissions.storage = true;
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&permissions_changed),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut declaration_changed = plugin.clone();
        declaration_changed.package.context_actions[0].label = "Changed".to_owned();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&declaration_changed),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        let mut action_removed = plugin.clone();
        action_removed.package.context_actions.clear();
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&action_removed),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );

        let mut command_changed = snapshot.clone();
        command_changed.command = "other".to_owned();
        assert!(
            validate_context_action_snapshot(
                &command_changed,
                Some(42),
                Some(&target),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        assert!(
            validate_context_action_snapshot(
                &snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&plugin),
                Some(ContextActionPlatform::Macos),
            )
            .is_ok()
        );
        let mac_only_action = installed(
            "com.example.mac",
            "Mac",
            &[("mac_only", "Mac Only", "open", 50, "folder", "macos")],
        );
        let mac_choices = collect_context_actions(
            &target,
            std::slice::from_ref(&mac_only_action),
            ContextActionPlatform::Macos,
        );
        let mac_snapshot = mac_choices[0].snapshot.clone();
        assert!(
            validate_context_action_snapshot(
                &mac_snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&mac_only_action),
                Some(ContextActionPlatform::Windows),
            )
            .is_err()
        );
        assert!(
            validate_context_action_snapshot(
                &mac_snapshot,
                Some(42),
                Some(&target),
                std::slice::from_ref(&mac_only_action),
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn argument_matches_protocol_schema_vector_and_rejects_invalid_targets() {
        let snapshot = ContextActionSnapshot {
            result_key: 42,
            target: HostContextTarget {
                result_key: 42,
                path: r"D:\code\pipit".to_owned(),
                kind: HostContextKind::Folder,
                source: HOST_SOURCE_FILES.to_owned(),
            },
            plugin_id: "com.example.ide".to_owned(),
            plugin_name: "IDE".to_owned(),
            plugin_version: "1.0.0".to_owned(),
            plugin_permissions: PluginPermissions::default(),
            action: PluginContextActionSpec {
                id: "open_vscode".to_owned(),
                label: "Open in VS Code".to_owned(),
                command: "open".to_owned(),
                targets: vec![ContextActionTargetKind::Folder],
                platforms: vec![ContextActionPlatform::Windows],
                priority: 80,
            },
            command: "open".to_owned(),
        };
        #[cfg(windows)]
        assert_eq!(
            build_context_action_argument(&snapshot).unwrap(),
            r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"D:\\code\\pipit"},"selection":{"item_key":"42","source":"host.files"}}"#
        );

        let mut bad_target = snapshot.clone();
        bad_target.target.path = "relative/path".to_owned();
        assert!(build_context_action_argument(&bad_target).is_err());
        let mut bad_source = snapshot.clone();
        bad_source.target.source = "Bad Source".to_owned();
        assert!(build_context_action_argument(&bad_source).is_err());
        let mut bad_key = snapshot.clone();
        bad_key.target.result_key = 7;
        assert!(build_context_action_argument(&bad_key).is_err());
        let mut bad_command = snapshot.clone();
        bad_command.command = "other".to_owned();
        assert!(build_context_action_argument(&bad_command).is_err());
        let mut bad_action = snapshot.clone();
        bad_action.action.id.clear();
        assert!(build_context_action_argument(&bad_action).is_err());
    }

    #[test]
    fn pagination_plan_covers_zero_through_twenty_four_actions() {
        for total in [0usize, 1, 7, 8, 9] {
            let plan = action_page_plan(total, 0);
            assert_eq!(plan.page, 0);
            assert_eq!(plan.total_pages, 1);
            assert_eq!((plan.start, plan.end), (0, total));
            assert!(!plan.has_previous);
            assert_eq!(plan.remaining, 0);
        }
        let plan = action_page_plan(24, 0);
        assert_eq!(
            (plan.page, plan.total_pages, plan.start, plan.end),
            (0, 3, 0, 8)
        );
        assert_eq!((plan.remaining, plan.has_previous), (16, false));
        let plan = action_page_plan(24, 1);
        assert_eq!((plan.page, plan.start, plan.end), (1, 8, 16));
        assert_eq!((plan.remaining, plan.has_previous), (8, true));
        let plan = action_page_plan(24, 2);
        assert_eq!((plan.page, plan.start, plan.end), (2, 16, 24));
        assert_eq!((plan.remaining, plan.has_previous), (0, true));
        assert_eq!(action_page_plan(24, 99).page, 2);
    }
}
