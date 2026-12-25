//! V4 folder context action decoding and host path validation.

use pipit_plugin_sdk::context::{ContextActionArgument, ContextActionTargetKind};

use crate::providers::{IdeProvider, provider_by_id};

/// The host caps context targets at 2048 bytes; the protocol field allows 4096.
pub(crate) const MAX_CONTEXT_PATH_BYTES: usize = 2048;
pub(crate) const CONTEXT_COMMAND_ID: &str = "open_from_context";

/// Maps a static manifest action ID to its exact IDE provider. Unknown or
/// cross-product action IDs are rejected instead of falling back to a family.
pub(crate) fn provider_for_context_action(action_id: &str) -> Option<&'static IdeProvider> {
    let provider_id = match action_id {
        "open_vscode" => "vscode",
        "open_idea" => "idea",
        "open_vscode_insiders" => "vscode-insiders",
        "open_vscodium" => "vscodium",
        "open_pycharm" => "pycharm",
        "open_webstorm" => "webstorm",
        "open_goland" => "goland",
        "open_clion" => "clion",
        "open_rider" => "rider",
        "open_rustrover" => "rustrover",
        "open_phpstorm" => "phpstorm",
        "open_datagrip" => "datagrip",
        "open_rubymine" => "rubymine",
        "open_zed" => "zed",
        "open_sublime" => "sublime",
        _ => return None,
    };
    provider_by_id(provider_id)
}

/// Strictly decodes `open_from_context` arguments. The path comes only from the
/// validated host target; selection metadata is never used to infer or persist
/// a path.
pub(crate) fn parse_context_action(
    argument: &str,
) -> Result<(&'static IdeProvider, String), String> {
    let decoded = ContextActionArgument::decode_json(argument)
        .map_err(|error| format!("上下文动作参数无效：{error}"))?;
    let provider = provider_for_context_action(&decoded.action_id)
        .ok_or_else(|| format!("未知的上下文动作：{}", decoded.action_id))?;
    if decoded.target.kind != ContextActionTargetKind::Folder {
        return Err("上下文动作仅支持文件夹目标".to_owned());
    }
    let path = validate_context_folder_path(&decoded.target.path)
        .ok_or_else(|| "目标文件夹路径无效或不受支持".to_owned())?;
    Ok((provider, path))
}

/// Validates a context folder path with the host 2048-byte limit: non-empty,
/// no control characters or replacement characters, no `..` component, and an
/// absolute local Windows drive, UNC, or POSIX path. Remote/SSH/WSL/Dev
/// Container URIs are not local absolute paths and are rejected.
pub(crate) fn validate_context_folder_path(path: &str) -> Option<String> {
    if path.is_empty()
        || path.len() > MAX_CONTEXT_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.contains('\u{FFFD}')
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return None;
    }
    let bytes = path.as_bytes();
    let drive_path = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    let unc_path = (path.starts_with("\\\\") || path.starts_with("//"))
        && path[2..]
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .count()
            >= 2;
    let posix_path = path.starts_with('/') && !path.starts_with("//") && path.len() > 1;
    (drive_path || unc_path || posix_path).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipit_plugin_sdk::context::{ContextActionSelection, ContextActionTarget};

    const ACTIONS: &[(&str, &str)] = &[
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

    fn context_json(
        action_id: &str,
        kind: ContextActionTargetKind,
        path: &str,
        item_key: &str,
        source: &str,
    ) -> String {
        ContextActionArgument::new(
            action_id,
            ContextActionTarget {
                kind,
                path: path.to_owned(),
            },
            ContextActionSelection {
                item_key: item_key.to_owned(),
                source: source.to_owned(),
            },
        )
        .encode_json()
        .expect("valid context action")
    }

    #[test]
    fn maps_all_fifteen_context_actions_exactly() {
        assert_eq!(ACTIONS.len(), 15);
        for (action_id, provider_id) in ACTIONS {
            let provider = provider_for_context_action(action_id)
                .unwrap_or_else(|| panic!("missing action {action_id}"));
            assert_eq!(provider.id, *provider_id);
        }
        for unknown in [
            "",
            "open_unknown",
            "open_vscode_insider",
            "OPEN_VSCODE",
            "vscode",
        ] {
            assert!(provider_for_context_action(unknown).is_none(), "{unknown}");
        }
    }

    #[test]
    fn validates_absolute_local_paths_and_boundaries() {
        for valid in [
            r"C:\work\project",
            "C:/work/project",
            r"\\server\share\project",
            "//server/share/project",
            "/Users/test/project",
            "/tmp/项目 folder",
            "/tmp/project with spaces",
            r"\\?\C:\work\project",
        ] {
            assert_eq!(
                validate_context_folder_path(valid).as_deref(),
                Some(valid),
                "{valid}"
            );
        }

        for invalid in [
            "",
            "   ",
            "relative/path",
            "./relative",
            r"relative\path",
            r"C:relative",
            r"\root-only",
            "/",
            r"\\server",
            "//server",
            r"\\",
            "/tmp/../etc",
            r"C:\work\..\other",
            r"\\server\share\..\project",
            "/tmp/bad\nline",
            "C:\\bad\tname",
            "/tmp/bad\0name",
            "/tmp/bad\u{0007}name",
            "/tmp/\u{FFFD}",
            "file:///Users/test/project",
            "vscode-remote://ssh-remote+host/work",
            "ssh://host/work",
            "wsl://Ubuntu/work",
            "dev-container://container/work",
            "C:\\project\u{FFFD}",
        ] {
            assert_eq!(validate_context_folder_path(invalid), None, "{invalid}");
        }

        let path_1024 = format!("/{}", "a".repeat(1023));
        let path_1025 = format!("/{}", "a".repeat(1024));
        let path_2048 = format!("/{}", "a".repeat(2047));
        let path_2049 = format!("/{}", "a".repeat(2048));
        assert_eq!(path_1024.len(), 1024);
        assert_eq!(path_1025.len(), 1025);
        assert_eq!(path_2048.len(), 2048);
        assert_eq!(path_2049.len(), 2049);
        assert!(validate_context_folder_path(&path_1024).is_some());
        assert!(validate_context_folder_path(&path_1025).is_some());
        assert!(validate_context_folder_path(&path_2048).is_some());
        assert!(validate_context_folder_path(&path_2049).is_none());

        let unicode_fit = format!("/{}", "项".repeat(682));
        let unicode_over = format!("/{}", "项".repeat(683));
        assert!(unicode_fit.len() <= 2048);
        assert_eq!(
            validate_context_folder_path(&unicode_fit),
            Some(unicode_fit)
        );
        assert!(unicode_over.len() > 2048);
        assert!(validate_context_folder_path(&unicode_over).is_none());
    }

    #[test]
    fn decodes_context_argument_and_never_uses_selection_to_infer_path() {
        let argument = context_json(
            "open_pycharm",
            ContextActionTargetKind::Folder,
            r"C:\work\shop",
            r"D:\evil-from-selection",
            "host.path",
        );
        let (provider, path) = parse_context_action(&argument).expect("valid context action");
        assert_eq!(provider.id, "pycharm");
        assert_eq!(path, r"C:\work\shop");

        let argument = context_json(
            "open_vscode",
            ContextActionTargetKind::Folder,
            "/Users/test/project",
            "not-a-path",
            "host.files",
        );
        let (provider, path) = parse_context_action(&argument).expect("valid POSIX context action");
        assert_eq!(provider.id, "vscode");
        assert_eq!(path, "/Users/test/project");
    }

    #[test]
    fn rejects_unknown_mismatched_file_target_and_invalid_paths() {
        let unknown = context_json(
            "open_unknown",
            ContextActionTargetKind::Folder,
            r"C:\work\shop",
            "42",
            "host.files",
        );
        assert!(parse_context_action(&unknown).unwrap_err().contains("未知"));

        let file_target = context_json(
            "open_vscode",
            ContextActionTargetKind::File,
            r"C:\work\shop",
            "42",
            "host.files",
        );
        assert!(parse_context_action(&file_target).is_err());

        for path in [
            "relative/shop",
            r"C:\work\..\shop",
            "/tmp/bad\nline",
            "file:///C:/work/shop",
            "vscode-remote://ssh-remote+host/work",
        ] {
            let argument = context_json(
                "open_vscode",
                ContextActionTargetKind::Folder,
                path,
                "42",
                "host.files",
            );
            assert!(
                parse_context_action(&argument).is_err(),
                "{path} should be rejected"
            );
        }

        let too_long_for_host = format!("/{}", "a".repeat(2050));
        assert!(too_long_for_host.len() <= 4096);
        let argument = context_json(
            "open_vscode",
            ContextActionTargetKind::Folder,
            &too_long_for_host,
            "42",
            "host.files",
        );
        assert!(parse_context_action(&argument).is_err());

        assert!(parse_context_action("not json").is_err());
        assert!(
            parse_context_action(
                r#"{"schema_version":2,"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/work"},"selection":{"item_key":"42","source":"host.files"}}"#
            )
            .is_err()
        );
        assert!(
            parse_context_action(
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/work"},"selection":{"item_key":"","source":"host.files"}}"#
            )
            .is_err()
        );
    }
}
