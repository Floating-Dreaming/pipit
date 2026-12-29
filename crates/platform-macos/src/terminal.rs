//! macOS terminal application detection, selection and invocation helpers.
//!
//! Selection is a pure function over candidate `.app` bundles so the order,
//! environment override and error cases can be unit tested on every target.
//! `/Applications` and `~/Applications` are searched for third-party
//! terminals, with Terminal.app as the system fallback.

use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// Environment override for the preferred macOS terminal: a known terminal
/// name (`Terminal`, `iTerm`, `Warp`, `WezTerm`, `Ghostty`) or an absolute
/// `.app` bundle path.
pub const TERMINAL_ENV: &str = "PIPIT_TERMINAL";

const MAX_BUNDLE_CANDIDATES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalKind {
    Terminal,
    Iterm,
    Warp,
    WezTerm,
    Ghostty,
}

impl TerminalKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Terminal => "Terminal.app",
            Self::Iterm => "iTerm.app",
            Self::Warp => "Warp.app",
            Self::WezTerm => "WezTerm.app",
            Self::Ghostty => "Ghostty.app",
        }
    }

    fn bundle_names(self) -> &'static [&'static str] {
        match self {
            Self::Terminal => &["Terminal.app"],
            Self::Iterm => &["iTerm.app", "iTerm2.app"],
            Self::Warp => &["Warp.app"],
            Self::WezTerm => &["WezTerm.app"],
            Self::Ghostty => &["Ghostty.app"],
        }
    }

    /// Terminal.app lives under system utilities on modern macOS; those
    /// locations are checked before `/Applications`.
    fn system_roots(self) -> &'static [&'static str] {
        match self {
            Self::Terminal => &[
                "/System/Applications/Utilities",
                "/Applications/Utilities",
                "/System/Applications",
            ],
            Self::Iterm | Self::Warp | Self::WezTerm | Self::Ghostty => &[],
        }
    }
}

/// Terminal preference for opening a directory.
const DIRECTORY_ORDER: &[TerminalKind] = &[
    TerminalKind::Iterm,
    TerminalKind::Warp,
    TerminalKind::WezTerm,
    TerminalKind::Ghostty,
    TerminalKind::Terminal,
];

/// Terminals that can run a command in a new window. iTerm and Terminal use
/// AppleScript; Ghostty and WezTerm launch the command through their own
/// argv. Warp only opens directories and is never chosen for commands.
const COMMAND_ORDER: &[TerminalKind] = &[
    TerminalKind::Iterm,
    TerminalKind::Ghostty,
    TerminalKind::WezTerm,
    TerminalKind::Terminal,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSelection {
    pub kind: TerminalKind,
    pub bundle: PathBuf,
}

const TERMINAL_COMMAND_SCRIPT: &str = "on run argv\n  tell application \"Terminal\"\n    activate\n    do script (item 1 of argv)\n  end tell\nend run";
const ITERM_COMMAND_SCRIPT: &str = "on run argv\n  tell application \"iTerm\"\n    activate\n    create window with default profile\n    tell current session of current window\n      write text (item 1 of argv)\n    end tell\n  end tell\nend run";

/// Returns the AppleScript that runs `argv` item 1 in the selected terminal.
pub fn terminal_command_script(kind: TerminalKind) -> Result<&'static str, String> {
    match kind {
        TerminalKind::Terminal => Ok(TERMINAL_COMMAND_SCRIPT),
        TerminalKind::Iterm => Ok(ITERM_COMMAND_SCRIPT),
        other => Err(format!(
            "terminal {} has no AppleScript command runner",
            other.name()
        )),
    }
}

fn normalize_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".app").unwrap_or(&lower).to_owned()
}

fn kind_from_name(name: &str) -> Option<TerminalKind> {
    match normalize_name(name).as_str() {
        "terminal" => Some(TerminalKind::Terminal),
        "iterm" | "iterm2" => Some(TerminalKind::Iterm),
        "warp" => Some(TerminalKind::Warp),
        "wezterm" => Some(TerminalKind::WezTerm),
        "ghostty" => Some(TerminalKind::Ghostty),
        _ => None,
    }
}

/// Returns the candidate `.app` bundle paths for `kind` in preference order.
pub fn candidate_bundles(kind: TerminalKind, home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |root: PathBuf| {
        if roots.len() < MAX_BUNDLE_CANDIDATES && !roots.contains(&root) {
            roots.push(root);
        }
    };
    for root in kind.system_roots() {
        push_root(PathBuf::from(root));
    }
    push_root(PathBuf::from("/Applications"));
    if let Some(home) = home {
        push_root(home.join("Applications"));
    }
    let mut bundles = Vec::new();
    for root in roots {
        for name in kind.bundle_names() {
            let path = root.join(name);
            if !bundles.contains(&path) {
                bundles.push(path);
            }
        }
    }
    bundles
}

fn ensure_allowed(kind: TerminalKind, allowed: &[TerminalKind]) -> Result<(), String> {
    if allowed.contains(&kind) {
        Ok(())
    } else {
        Err(format!(
            "configured terminal {} cannot run plugin commands; use iTerm.app, Ghostty.app, WezTerm.app or Terminal.app",
            kind.name()
        ))
    }
}

fn select_configured(
    value: &str,
    home: Option<&Path>,
    allowed: &[TerminalKind],
    is_bundle: &impl Fn(&Path) -> bool,
) -> Result<TerminalSelection, String> {
    if value.contains('/') || value.contains('\\') {
        let expanded_text = if let Some(rest) = value.strip_prefix("~/") {
            let home =
                home.ok_or_else(|| "cannot resolve `~` without a home directory".to_owned())?;
            format!("{}/{rest}", home.to_string_lossy().trim_end_matches('/'))
        } else {
            value.to_owned()
        };
        if !expanded_text.starts_with('/') && !Path::new(&expanded_text).is_absolute() {
            return Err(format!(
                "configured terminal `{value}` must be an absolute .app path"
            ));
        }
        let expanded = PathBuf::from(expanded_text);
        let kind = expanded
            .file_stem()
            .and_then(OsStr::to_str)
            .and_then(kind_from_name)
            .ok_or_else(|| {
                format!(
                    "unsupported configured terminal `{value}`; expected iTerm, Ghostty, WezTerm, Warp or Terminal"
                )
            })?;
        if !is_bundle(&expanded) {
            return Err(format!(
                "configured terminal `{value}` is not an installed application bundle"
            ));
        }
        ensure_allowed(kind, allowed)?;
        Ok(TerminalSelection {
            kind,
            bundle: expanded,
        })
    } else {
        let kind = kind_from_name(value).ok_or_else(|| {
            format!(
                "unsupported configured terminal `{value}`; expected iTerm, Ghostty, WezTerm, Warp or Terminal"
            )
        })?;
        ensure_allowed(kind, allowed)?;
        let bundle = candidate_bundles(kind, home)
            .into_iter()
            .find(|path| is_bundle(path))
            .ok_or_else(|| format!("configured terminal `{value}` was not found"))?;
        Ok(TerminalSelection { kind, bundle })
    }
}

/// Selects the macOS terminal to use.
///
/// A configured value (env override) wins over detection and must exist and
/// be supported; an invalid or missing configured terminal is rejected with a
/// clear error. Without configuration, candidates are probed in preference
/// order and missing bundles are skipped; Terminal.app is the last fallback.
/// `require_command` restricts the choice to terminals that can execute a
/// plugin command in a new window (iTerm, Ghostty, WezTerm, Terminal).
pub fn select_terminal(
    configured: Option<&str>,
    home: Option<&Path>,
    require_command: bool,
    is_bundle: impl Fn(&Path) -> bool,
) -> Result<TerminalSelection, String> {
    let allowed: &[TerminalKind] = if require_command {
        COMMAND_ORDER
    } else {
        DIRECTORY_ORDER
    };
    if let Some(value) = configured.map(str::trim).filter(|value| !value.is_empty()) {
        return select_configured(value, home, allowed, &is_bundle);
    }
    for kind in allowed {
        if let Some(bundle) = candidate_bundles(*kind, home)
            .into_iter()
            .find(|path| is_bundle(path))
        {
            return Ok(TerminalSelection {
                kind: *kind,
                bundle,
            });
        }
    }
    Err(if require_command {
        "no supported terminal found (need iTerm.app, Ghostty.app, WezTerm.app or Terminal.app)"
            .to_owned()
    } else {
        "no supported terminal application was found".to_owned()
    })
}

/// Selects a terminal for the current user from the environment and disk.
pub fn select_installed_terminal(require_command: bool) -> Result<TerminalSelection, String> {
    let configured = env::var(TERMINAL_ENV).ok();
    let home = env::var_os("HOME").map(PathBuf::from);
    select_terminal(
        configured.as_deref(),
        home.as_deref(),
        require_command,
        |path| path.is_dir() && path.join("Contents/Info.plist").is_file(),
    )
}

/// Builds the executable and argv that run `program` with `args` in a new
/// window of `kind`, optionally starting in `cwd`.
///
/// Terminal.app and iTerm keep the AppleScript path: the command is
/// single-quoted for the POSIX shell and passed to `osascript` as `argv`,
/// never interpolated into the AppleScript source. Ghostty and WezTerm pass a
/// structured argv directly, so nothing is ever concatenated into a shell
/// string for them. Warp only opens directories and returns a clear error.
pub fn command_launch(
    kind: TerminalKind,
    bundle: &Path,
    cwd: Option<&str>,
    program: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), String> {
    let cwd = cwd.filter(|directory| !directory.is_empty());
    match kind {
        TerminalKind::Terminal | TerminalKind::Iterm => {
            let program = program
                .to_str()
                .ok_or_else(|| "terminal program path is not valid UTF-8".to_owned())?;
            let mut command = String::new();
            if let Some(directory) = cwd {
                command.push_str("cd -- ");
                command.push_str(&crate::plugin_launch::quote_shell_token(directory)?);
                command.push_str(" && ");
            }
            command.push_str("exec ");
            command.push_str(&crate::plugin_launch::quote_shell_token(program)?);
            for arg in args {
                command.push(' ');
                command.push_str(&crate::plugin_launch::quote_shell_token(arg)?);
            }
            let script = terminal_command_script(kind)?;
            Ok((
                PathBuf::from(crate::plugin_launch::OSASCRIPT_PROGRAM),
                vec!["-e".to_owned(), script.to_owned(), command],
            ))
        }
        TerminalKind::Ghostty => {
            let bundle = bundle
                .to_str()
                .ok_or_else(|| "terminal application path is not valid UTF-8".to_owned())?;
            let program = program
                .to_str()
                .ok_or_else(|| "terminal program path is not valid UTF-8".to_owned())?;
            if program.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
                return Err("command contains an embedded NUL".to_owned());
            }
            let mut argv = vec!["-na".to_owned(), bundle.to_owned(), "--args".to_owned()];
            if let Some(directory) = cwd {
                argv.push(format!("--working-directory={directory}"));
            }
            argv.push("-e".to_owned());
            argv.push(program.to_owned());
            argv.extend(args.iter().cloned());
            Ok((PathBuf::from(crate::plugin_launch::OPEN_PROGRAM), argv))
        }
        TerminalKind::WezTerm => {
            let program = program
                .to_str()
                .ok_or_else(|| "terminal program path is not valid UTF-8".to_owned())?;
            if program.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
                return Err("command contains an embedded NUL".to_owned());
            }
            let mut argv = vec!["start".to_owned()];
            if let Some(directory) = cwd {
                argv.push("--cwd".to_owned());
                argv.push(directory.to_owned());
            }
            argv.push("--".to_owned());
            argv.push(program.to_owned());
            argv.extend(args.iter().cloned());
            Ok((bundle.join("Contents/MacOS/wezterm"), argv))
        }
        TerminalKind::Warp => Err(format!(
            "terminal {} cannot run commands in a new window (directory only); choose iTerm.app, Ghostty.app, WezTerm.app or Terminal.app",
            kind.name()
        )),
    }
}

/// Builds the `/usr/bin/open` arguments that open `directory` in the
/// selected terminal.
pub fn build_open_directory_args(
    selection: &TerminalSelection,
    directory: &Path,
) -> Result<Vec<OsString>, String> {
    let bundle = selection
        .bundle
        .to_str()
        .ok_or_else(|| "terminal application path is not valid UTF-8".to_owned())?;
    let directory = directory
        .to_str()
        .ok_or_else(|| "working directory path is not valid UTF-8".to_owned())?;
    let args: Vec<String> = match selection.kind {
        TerminalKind::Terminal | TerminalKind::Iterm | TerminalKind::Warp => {
            vec!["-a".to_owned(), bundle.to_owned(), directory.to_owned()]
        }
        TerminalKind::WezTerm => vec![
            "-a".to_owned(),
            bundle.to_owned(),
            "--args".to_owned(),
            "start".to_owned(),
            "--cwd".to_owned(),
            directory.to_owned(),
        ],
        TerminalKind::Ghostty => vec![
            "-a".to_owned(),
            bundle.to_owned(),
            "--args".to_owned(),
            format!("--working-directory={directory}"),
        ],
    };
    Ok(args.into_iter().map(OsString::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn bundles(paths: &[&str]) -> impl Fn(&Path) -> bool {
        let set = paths
            .iter()
            .map(PathBuf::from)
            .collect::<HashSet<PathBuf>>();
        move |path: &Path| set.contains(path)
    }

    fn home() -> PathBuf {
        PathBuf::from("/Users/fixture")
    }

    #[test]
    fn detection_prefers_installed_alternatives_and_falls_back_to_terminal() {
        let installed = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/iTerm.app",
            "/Applications/Warp.app",
        ];
        let selected = select_terminal(None, Some(&home()), false, bundles(&installed)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Iterm);
        assert_eq!(selected.bundle, PathBuf::from("/Applications/iTerm.app"));

        let selected = select_terminal(
            None,
            Some(&home()),
            false,
            bundles(&["/Applications/Warp.app", "/Applications/Ghostty.app"]),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::Warp);

        let user_wez = "/Users/fixture/Applications/WezTerm.app";
        let selected = select_terminal(
            None,
            Some(&home()),
            false,
            bundles(&["/System/Applications/Utilities/Terminal.app", user_wez]),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::WezTerm);
        assert_eq!(selected.bundle, PathBuf::from(user_wez));

        let selected = select_terminal(
            None,
            Some(&home()),
            false,
            bundles(&["/System/Applications/Utilities/Terminal.app"]),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::Terminal);
        assert!(
            select_terminal(None, Some(&home()), false, bundles(&[])).is_err(),
            "missing terminals must be rejected instead of assumed"
        );
    }

    #[test]
    fn configured_bundle_must_contain_info_plist() {
        let temp = env::temp_dir().join(format!("pipit-terminal-{}", std::process::id()));
        let valid = temp.join("Applications/Warp.app");
        let broken = temp.join("Applications/iTerm.app");
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(valid.join("Contents")).unwrap();
        std::fs::write(valid.join("Contents/Info.plist"), b"<plist/>").unwrap();
        std::fs::create_dir_all(&broken).unwrap();

        let is_bundle = |path: &Path| path.is_dir() && path.join("Contents/Info.plist").is_file();
        let valid_text = valid.to_str().unwrap();
        let broken_text = broken.to_str().unwrap();
        let selected = select_terminal(Some(valid_text), None, false, is_bundle).unwrap();
        assert_eq!(selected.kind, TerminalKind::Warp);
        assert!(
            select_terminal(Some(broken_text), None, false, is_bundle).is_err(),
            "a configured bundle without Contents/Info.plist is rejected"
        );
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn configured_terminal_overrides_detection_and_rejects_missing_or_unknown() {
        let installed = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/iTerm.app",
            "/Applications/Warp.app",
            "/Applications/Ghostty.app",
        ];
        let selected =
            select_terminal(Some("Warp"), Some(&home()), false, bundles(&installed)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Warp);
        assert_eq!(selected.bundle, PathBuf::from("/Applications/Warp.app"));

        let selected = select_terminal(
            Some("/Applications/Ghostty.app"),
            Some(&home()),
            false,
            bundles(&installed),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::Ghostty);

        let selected = select_terminal(
            Some("~/Applications/Missing.app"),
            Some(&home()),
            false,
            bundles(&installed),
        );
        assert!(selected.is_err());

        assert!(
            select_terminal(Some("WezTerm"), Some(&home()), false, bundles(&installed)).is_err(),
            "configured missing terminal must produce a clear error"
        );
        assert!(
            select_terminal(
                Some("UnknownTerm"),
                Some(&home()),
                false,
                bundles(&installed)
            )
            .is_err()
        );
        assert!(
            select_terminal(
                Some("/Applications/Unknown.app"),
                Some(&home()),
                false,
                bundles(&installed)
            )
            .is_err()
        );
        assert!(
            select_terminal(
                Some("/Applications/Warp.app"),
                Some(&home()),
                true,
                bundles(&installed)
            )
            .is_err(),
            "command launches reject non-AppleScript terminals"
        );
    }

    #[test]
    fn command_selection_follows_iterm_ghostty_wezterm_terminal_order() {
        let only_ghostty = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/Ghostty.app",
        ];
        let selected = select_terminal(None, Some(&home()), true, bundles(&only_ghostty)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Ghostty);
        assert_eq!(selected.bundle, PathBuf::from("/Applications/Ghostty.app"));

        let iterm_and_ghostty = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/Ghostty.app",
            "/Applications/iTerm.app",
        ];
        let selected =
            select_terminal(None, Some(&home()), true, bundles(&iterm_and_ghostty)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Iterm);

        let ghostty_and_wezterm = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/WezTerm.app",
            "/Applications/Ghostty.app",
        ];
        let selected =
            select_terminal(None, Some(&home()), true, bundles(&ghostty_and_wezterm)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Ghostty);

        let wezterm_and_terminal = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/WezTerm.app",
        ];
        let selected =
            select_terminal(None, Some(&home()), true, bundles(&wezterm_and_terminal)).unwrap();
        assert_eq!(selected.kind, TerminalKind::WezTerm);
        assert_eq!(selected.bundle, PathBuf::from("/Applications/WezTerm.app"));

        let with_warp = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/Warp.app",
        ];
        let selected = select_terminal(None, Some(&home()), true, bundles(&with_warp)).unwrap();
        assert_eq!(selected.kind, TerminalKind::Terminal);

        let none = select_terminal(None, Some(&home()), true, bundles(&[])).unwrap_err();
        for expected in ["iTerm.app", "Ghostty.app", "WezTerm.app", "Terminal.app"] {
            assert!(none.contains(expected), "{none}");
        }
        assert!(!none.contains("use Terminal.app or iTerm.app"));
    }

    #[test]
    fn open_directory_args_match_each_terminal() {
        let directory = Path::new("/Users/fixture/My Project");
        let selection = TerminalSelection {
            kind: TerminalKind::Terminal,
            bundle: PathBuf::from("/System/Applications/Utilities/Terminal.app"),
        };
        let args = build_open_directory_args(&selection, directory).unwrap();
        assert_eq!(
            args,
            vec![
                OsString::from("-a"),
                OsString::from("/System/Applications/Utilities/Terminal.app"),
                OsString::from("/Users/fixture/My Project"),
            ]
        );

        let selection = TerminalSelection {
            kind: TerminalKind::WezTerm,
            bundle: PathBuf::from("/Applications/WezTerm.app"),
        };
        let args = build_open_directory_args(&selection, directory).unwrap();
        assert_eq!(
            args,
            vec![
                "-a",
                "/Applications/WezTerm.app",
                "--args",
                "start",
                "--cwd",
                "/Users/fixture/My Project"
            ]
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
        );

        let selection = TerminalSelection {
            kind: TerminalKind::Ghostty,
            bundle: PathBuf::from("/Applications/Ghostty.app"),
        };
        let args = build_open_directory_args(&selection, directory).unwrap();
        assert_eq!(
            args,
            vec![
                "-a",
                "/Applications/Ghostty.app",
                "--args",
                "--working-directory=/Users/fixture/My Project"
            ]
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn command_scripts_support_terminal_and_iterm_only() {
        assert!(
            terminal_command_script(TerminalKind::Terminal)
                .unwrap()
                .contains("Terminal")
        );
        assert!(
            terminal_command_script(TerminalKind::Iterm)
                .unwrap()
                .contains("iTerm")
        );
        assert!(terminal_command_script(TerminalKind::Warp).is_err());
        assert!(terminal_command_script(TerminalKind::WezTerm).is_err());
        assert!(terminal_command_script(TerminalKind::Ghostty).is_err());
    }

    #[test]
    fn configured_terminal_names_and_paths_for_command_launches() {
        let installed = [
            "/System/Applications/Utilities/Terminal.app",
            "/Applications/iTerm.app",
            "/Applications/Ghostty.app",
            "/Applications/WezTerm.app",
            "/Applications/Warp.app",
        ];
        for (value, expected) in [
            ("iterm2", TerminalKind::Iterm),
            ("ITERM", TerminalKind::Iterm),
            ("ghostty", TerminalKind::Ghostty),
            ("Ghostty.app", TerminalKind::Ghostty),
            ("wezterm", TerminalKind::WezTerm),
            ("terminal", TerminalKind::Terminal),
        ] {
            let selected =
                select_terminal(Some(value), Some(&home()), true, bundles(&installed)).unwrap();
            assert_eq!(selected.kind, expected, "configured value `{value}`");
        }

        let selected = select_terminal(
            Some("/Applications/WezTerm.app"),
            Some(&home()),
            true,
            bundles(&installed),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::WezTerm);
        assert_eq!(selected.bundle, PathBuf::from("/Applications/WezTerm.app"));

        let selected = select_terminal(
            Some("/Applications/Ghostty.app"),
            Some(&home()),
            true,
            bundles(&installed),
        )
        .unwrap();
        assert_eq!(selected.kind, TerminalKind::Ghostty);

        let warp =
            select_terminal(Some("Warp"), Some(&home()), true, bundles(&installed)).unwrap_err();
        assert!(warp.contains("Warp.app"), "{warp}");
        assert!(warp.contains("Ghostty.app"), "{warp}");
        assert!(warp.contains("WezTerm.app"), "{warp}");
        assert!(!warp.contains("use Terminal.app or iTerm.app"), "{warp}");

        let warp_path = select_terminal(
            Some("/Applications/Warp.app"),
            Some(&home()),
            true,
            bundles(&installed),
        )
        .unwrap_err();
        assert!(warp_path.contains("Warp.app"), "{warp_path}");

        let unknown = select_terminal(
            Some("UnknownTerm"),
            Some(&home()),
            true,
            bundles(&installed),
        )
        .unwrap_err();
        assert!(unknown.contains("Ghostty"), "{unknown}");
        assert!(unknown.contains("WezTerm"), "{unknown}");
        assert!(
            !unknown.contains("use Terminal.app or iTerm.app"),
            "{unknown}"
        );

        let missing = select_terminal(
            Some("Ghostty"),
            Some(&home()),
            true,
            bundles(&["/Applications/iTerm.app"]),
        )
        .unwrap_err();
        assert!(missing.contains("Ghostty"), "{missing}");

        let missing_path = select_terminal(
            Some("/Applications/Ghostty.app"),
            Some(&home()),
            true,
            bundles(&["/Applications/iTerm.app"]),
        )
        .unwrap_err();
        assert!(missing_path.contains("Ghostty"), "{missing_path}");
    }

    #[test]
    fn command_launch_builds_structured_argv_for_ghostty_and_wezterm() {
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let program = Path::new("/opt/homebrew/bin/codex");
        let args = ["resume".to_owned(), "id with 'quote'; rm -rf ~".to_owned()];
        let cwd = Some("/Users/fixture/My Project $(touch pwned)");

        let (program_path, argv) = command_launch(
            TerminalKind::Ghostty,
            Path::new("/Applications/Ghostty.app"),
            cwd,
            program,
            &args,
        )
        .unwrap();
        assert_eq!(program_path, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            argv,
            strings(&[
                "-na",
                "/Applications/Ghostty.app",
                "--args",
                "--working-directory=/Users/fixture/My Project $(touch pwned)",
                "-e",
                "/opt/homebrew/bin/codex",
                "resume",
                "id with 'quote'; rm -rf ~",
            ])
        );

        let (program_path, argv) = command_launch(
            TerminalKind::WezTerm,
            Path::new("/Applications/WezTerm.app"),
            cwd,
            program,
            &args,
        )
        .unwrap();
        assert_eq!(
            program_path,
            PathBuf::from("/Applications/WezTerm.app/Contents/MacOS/wezterm")
        );
        assert_eq!(
            argv,
            strings(&[
                "start",
                "--cwd",
                "/Users/fixture/My Project $(touch pwned)",
                "--",
                "/opt/homebrew/bin/codex",
                "resume",
                "id with 'quote'; rm -rf ~",
            ])
        );

        let (program_path, argv) = command_launch(
            TerminalKind::Ghostty,
            Path::new("/Applications/Ghostty.app"),
            None,
            program,
            &[],
        )
        .unwrap();
        assert_eq!(program_path, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            argv,
            strings(&[
                "-na",
                "/Applications/Ghostty.app",
                "--args",
                "-e",
                "/opt/homebrew/bin/codex",
            ])
        );

        let (program_path, argv) = command_launch(
            TerminalKind::WezTerm,
            Path::new("/Applications/WezTerm.app"),
            None,
            program,
            &[],
        )
        .unwrap();
        assert_eq!(
            program_path,
            PathBuf::from("/Applications/WezTerm.app/Contents/MacOS/wezterm")
        );
        assert_eq!(argv, strings(&["start", "--", "/opt/homebrew/bin/codex"]));

        let err = command_launch(
            TerminalKind::Ghostty,
            Path::new("/Applications/Ghostty.app"),
            None,
            program,
            &["bad\0arg".to_owned()],
        )
        .unwrap_err();
        assert!(err.contains("NUL"), "{err}");
    }

    #[test]
    fn command_launch_preserves_applescript_paths_for_terminal_and_iterm() {
        let program = Path::new("/opt/homebrew/bin/codex");
        let args = ["resume".to_owned()];
        let cwd = Some("/Users/fixture/Project $(touch pwned)");

        let (program_path, argv) = command_launch(
            TerminalKind::Terminal,
            Path::new("/System/Applications/Utilities/Terminal.app"),
            cwd,
            program,
            &args,
        )
        .unwrap();
        assert_eq!(program_path, PathBuf::from("/usr/bin/osascript"));
        assert_eq!(argv[0], "-e");
        assert!(argv[1].contains("tell application") && argv[1].contains("Terminal"));
        assert_eq!(
            argv[2],
            "cd -- '/Users/fixture/Project $(touch pwned)' && exec '/opt/homebrew/bin/codex' 'resume'"
        );

        let (program_path, argv) = command_launch(
            TerminalKind::Iterm,
            Path::new("/Applications/iTerm.app"),
            None,
            program,
            &args,
        )
        .unwrap();
        assert_eq!(program_path, PathBuf::from("/usr/bin/osascript"));
        assert_eq!(argv[0], "-e");
        assert!(argv[1].contains("tell application") && argv[1].contains("iTerm"));
        assert_eq!(argv[2], "exec '/opt/homebrew/bin/codex' 'resume'");

        let err = command_launch(
            TerminalKind::Warp,
            Path::new("/Applications/Warp.app"),
            cwd,
            program,
            &args,
        )
        .unwrap_err();
        assert!(err.contains("Warp.app"), "{err}");
        assert!(!err.contains("use Terminal.app or iTerm.app"), "{err}");
    }
}
