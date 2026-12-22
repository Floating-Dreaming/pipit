//! Plugin process resolution and launch invocation construction.
//!
//! The pure helpers stay free of AppKit and process spawning so candidate
//! lists, quoting, and argv construction can be unit tested on every target.
//! Callers still validate program names against the plugin capability allowlist
//! before resolving or launching anything.

use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

const MAX_PROGRAM_NAME_BYTES: usize = 128;
const MAX_SEARCH_DIRS: usize = 64;

pub const OPEN_PROGRAM: &str = "/usr/bin/open";
pub const OSASCRIPT_PROGRAM: &str = "/usr/bin/osascript";

const FALLBACK_PROGRAM_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];

const HOME_PROGRAM_DIRS: &[&str] = &[".local/bin", ".cargo/bin", "bin"];

const TERMINAL_SCRIPT: &str = "on run argv\n  tell application \"Terminal\"\n    activate\n    do script (item 1 of argv)\n  end tell\nend run";

/// A fully structured process invocation. Arguments are passed as `argv`
/// without a shell on the non-terminal path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInvocation {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Validates a bounded executable name coming from a plugin.
pub fn validate_program_name(program: &str) -> Result<&str, String> {
    if program.chars().any(char::is_control) {
        return Err("invalid executable name".to_owned());
    }
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_PROGRAM_NAME_BYTES
        || trimmed.contains(['/', '\\', '*', '?', ':', '"', '\0'])
        || trimmed.contains("..")
    {
        return Err("invalid executable name".to_owned());
    }
    Ok(trimmed)
}

/// Builds the ordered search directories for plugin executables.
///
/// `PATH` entries are used when absolute, then common macOS locations are
/// appended so Finder launches with a minimal `PATH` still find Homebrew and
/// system tools. User-level bin directories follow. The list is bounded and
/// deduplicated.
pub fn program_search_dirs(path_env: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(path) = path_env {
        for directory in env::split_paths(path) {
            if directory.is_absolute() {
                push_unique_bounded(&mut directories, directory);
            }
        }
    }
    for directory in FALLBACK_PROGRAM_DIRS {
        push_unique_bounded(&mut directories, PathBuf::from(directory));
    }
    if let Some(home) = home {
        for relative in HOME_PROGRAM_DIRS {
            push_unique_bounded(&mut directories, home.join(relative));
        }
    }
    directories
}

fn push_unique_bounded(directories: &mut Vec<PathBuf>, directory: PathBuf) {
    if directories.len() < MAX_SEARCH_DIRS && !directories.contains(&directory) {
        directories.push(directory);
    }
}

/// Returns the executable search directories for the current user.
pub fn plugin_program_search_dirs() -> Vec<PathBuf> {
    let path = env::var_os("PATH");
    let home = env::var_os("HOME").map(PathBuf::from);
    program_search_dirs(path.as_deref(), home.as_deref())
}

/// Maps allowlisted plugin program names to their macOS application bundles.
pub fn known_app_bundle_names(program: &str) -> &'static [&'static str] {
    match program.to_ascii_lowercase().as_str() {
        "code" => &["Visual Studio Code.app"],
        "code-insiders" => &["Visual Studio Code - Insiders.app"],
        "codium" => &["VSCodium.app"],
        "cursor" => &["Cursor.app"],
        "idea" | "idea64" => &[
            "IntelliJ IDEA.app",
            "IntelliJ IDEA CE.app",
            "IntelliJ IDEA Ultimate.app",
            "IntelliJ IDEA Community Edition.app",
        ],
        "codex" => &["Codex.app"],
        "claude" => &["Claude.app"],
        "opencode" => &["OpenCode.app"],
        _ => &[],
    }
}

fn application_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = home {
        roots.push(home.join("Applications"));
    }
    roots
}

fn app_candidates_in(program: &str, roots: &[PathBuf]) -> Vec<PathBuf> {
    let Ok(program) = validate_program_name(program) else {
        return Vec::new();
    };
    let bundles = known_app_bundle_names(program);
    if bundles.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for root in roots {
        for bundle in bundles {
            candidates.push(root.join(bundle));
        }
    }
    candidates
}

/// Returns `.app` bundle candidates for a known GUI program.
pub fn app_bundle_candidates(program: &str, home: Option<&Path>) -> Vec<PathBuf> {
    app_candidates_in(program, &application_roots(home))
}

fn is_app_bundle(path: &Path) -> bool {
    path.is_dir() && path.join("Contents/Info.plist").is_file()
}

/// Resolves a known GUI program within explicit application roots.
pub fn resolve_app_bundle_in(program: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    app_candidates_in(program, roots)
        .into_iter()
        .find(|candidate| is_app_bundle(candidate))
}

/// Resolves a known GUI program under `/Applications` or `~/Applications`.
pub fn resolve_installed_app_bundle(program: &str) -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    resolve_app_bundle_in(program, &application_roots(home.as_deref()))
}

/// Builds the argv used to launch a resolved executable or `.app` bundle.
///
/// Application bundles are handed to `/usr/bin/open -a` directly without a
/// shell; regular executables keep their structured arguments.
pub fn build_invocation(executable: &Path, args: &[String]) -> Result<PluginInvocation, String> {
    if args.iter().any(|arg| arg.contains('\0')) {
        return Err("process arguments contain an embedded NUL".to_owned());
    }
    let is_app_bundle = executable
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
    if is_app_bundle {
        let bundle = executable
            .to_str()
            .ok_or_else(|| "application bundle path is not valid UTF-8".to_owned())?;
        let mut open_args = vec!["-a".to_owned(), bundle.to_owned()];
        if !args.is_empty() {
            open_args.push("--args".to_owned());
            open_args.extend_from_slice(args);
        }
        return Ok(PluginInvocation {
            program: PathBuf::from(OPEN_PROGRAM),
            args: open_args,
        });
    }
    Ok(PluginInvocation {
        program: executable.to_path_buf(),
        args: args.to_vec(),
    })
}

/// Quotes one token for a POSIX shell command line.
pub fn quote_shell_token(token: &str) -> Result<String, String> {
    if token.contains('\0') {
        return Err("shell command contains an embedded NUL".to_owned());
    }
    Ok(format!("'{}'", token.replace('\'', "'\\''")))
}

/// Builds the `osascript` invocation that opens Terminal and runs the target
/// command in `working_directory`.
///
/// Every plugin-controlled token is single-quoted for the POSIX shell and the
/// command itself is passed to AppleScript as `argv`, never interpolated into
/// the AppleScript source.
pub fn build_terminal_invocation(
    executable: &Path,
    args: &[String],
    working_directory: Option<&str>,
) -> Result<PluginInvocation, String> {
    let launch = build_invocation(executable, args)?;
    let mut command = String::new();
    if let Some(directory) = working_directory.filter(|directory| !directory.is_empty()) {
        command.push_str("cd -- ");
        command.push_str(&quote_shell_token(directory)?);
        command.push_str(" && ");
    }
    let program = launch
        .program
        .to_str()
        .ok_or_else(|| "terminal program path is not valid UTF-8".to_owned())?;
    command.push_str("exec ");
    command.push_str(&quote_shell_token(program)?);
    for arg in &launch.args {
        command.push(' ');
        command.push_str(&quote_shell_token(arg)?);
    }
    Ok(PluginInvocation {
        program: PathBuf::from(OSASCRIPT_PROGRAM),
        args: vec!["-e".to_owned(), TERMINAL_SCRIPT.to_owned(), command],
    })
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SEARCH_DIRS, PluginInvocation, app_bundle_candidates, build_invocation,
        build_terminal_invocation, program_search_dirs, quote_shell_token, resolve_app_bundle_in,
        validate_program_name,
    };
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process,
    };

    fn invocation_parts(invocation: &PluginInvocation) -> (PathBuf, Vec<String>) {
        (invocation.program.clone(), invocation.args.clone())
    }

    #[test]
    fn program_names_reject_paths_wildcards_traversal_and_controls() {
        assert!(validate_program_name("").is_err());
        assert!(validate_program_name("   ").is_err());
        assert!(validate_program_name("/usr/bin/open").is_err());
        assert!(validate_program_name(r"C:\Tools\agent.exe").is_err());
        assert!(validate_program_name("../code").is_err());
        assert!(validate_program_name("code*").is_err());
        assert!(validate_program_name("code?").is_err());
        assert!(validate_program_name("code:evil").is_err());
        assert!(validate_program_name("code\"evil").is_err());
        assert!(validate_program_name("code\n").is_err());
        assert!(validate_program_name("co\0de").is_err());
        assert!(validate_program_name(&"a".repeat(129)).is_err());
        assert_eq!(
            validate_program_name(" code-insiders ").unwrap(),
            "code-insiders"
        );
    }

    #[test]
    fn search_dirs_append_macos_locations_and_user_bins() {
        let temp = env::temp_dir();
        let custom = temp.join("pipit-custom-bin");
        let relative = PathBuf::from("relative-bin");
        let path_env = env::join_paths([custom.clone(), custom.clone(), relative.clone()]).unwrap();
        let home = Path::new("/Users/fixture");
        let directories = program_search_dirs(Some(&path_env), Some(home));

        assert_eq!(directories.first(), Some(&custom));
        assert_eq!(directories.iter().filter(|dir| *dir == &custom).count(), 1);
        assert!(!directories.contains(&relative));
        for expected in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            assert!(
                directories.contains(&PathBuf::from(expected)),
                "missing {expected}"
            );
        }
        for relative in [".local/bin", ".cargo/bin", "bin"] {
            assert!(directories.contains(&home.join(relative)));
        }
        assert!(directories.len() <= MAX_SEARCH_DIRS);
    }

    #[test]
    fn search_dirs_stay_bounded_when_path_is_large() {
        let entries = (0..200)
            .map(|index| env::temp_dir().join(format!("pipit-bin-{index}")))
            .collect::<Vec<_>>();
        let path_env = env::join_paths(entries).unwrap();
        let directories = program_search_dirs(Some(&path_env), Some(Path::new("/Users/fixture")));
        assert_eq!(directories.len(), MAX_SEARCH_DIRS);
    }

    #[test]
    fn app_candidates_cover_known_editors_in_system_and_user_apps() {
        let home = Path::new("/Users/fixture");
        let code = app_bundle_candidates("code", Some(home));
        assert_eq!(
            code.first(),
            Some(&Path::new("/Applications").join("Visual Studio Code.app"))
        );
        assert!(code.contains(&home.join("Applications").join("Visual Studio Code.app")));

        assert_eq!(
            app_bundle_candidates("code-insiders", None).first(),
            Some(&Path::new("/Applications").join("Visual Studio Code - Insiders.app"))
        );
        assert_eq!(
            app_bundle_candidates("codium", None).first(),
            Some(&Path::new("/Applications").join("VSCodium.app"))
        );
        let idea = app_bundle_candidates("idea64", None);
        assert_eq!(
            idea.first(),
            Some(&Path::new("/Applications").join("IntelliJ IDEA.app"))
        );
        assert!(
            idea.iter()
                .any(|path| path.ends_with("IntelliJ IDEA CE.app"))
        );
        assert!(app_bundle_candidates("../code", Some(home)).is_empty());
        assert!(app_bundle_candidates("unknown-tool", Some(home)).is_empty());
    }

    #[test]
    fn app_bundle_resolution_requires_contents_info_plist() {
        let root = env::temp_dir().join(format!("pipit-app-bundles-{}", process::id()));
        let valid = root.join("Visual Studio Code.app");
        let invalid = root.join("VSCodium.app");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(valid.join("Contents")).unwrap();
        fs::write(valid.join("Contents/Info.plist"), b"<plist/>").unwrap();
        fs::create_dir_all(invalid.join("Contents")).unwrap();

        let resolved = resolve_app_bundle_in("code", std::slice::from_ref(&root));
        assert_eq!(resolved, Some(valid));
        assert!(resolve_app_bundle_in("codium", std::slice::from_ref(&root)).is_none());
        assert!(resolve_app_bundle_in("unknown-tool", std::slice::from_ref(&root)).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn invocation_routes_app_bundles_through_open_without_shell() {
        let bundle = Path::new("/Applications/Visual Studio Code.app");
        let args = vec![
            "--reuse-window".to_owned(),
            "/Users/fixture/My Project".to_owned(),
        ];
        let invocation = build_invocation(bundle, &args).unwrap();
        assert_eq!(
            invocation_parts(&invocation),
            (
                PathBuf::from("/usr/bin/open"),
                vec![
                    "-a".to_owned(),
                    "/Applications/Visual Studio Code.app".to_owned(),
                    "--args".to_owned(),
                    "--reuse-window".to_owned(),
                    "/Users/fixture/My Project".to_owned(),
                ]
            )
        );

        let launch_only = build_invocation(bundle, &[]).unwrap();
        assert_eq!(
            launch_only.args,
            vec![
                "-a".to_owned(),
                "/Applications/Visual Studio Code.app".to_owned()
            ]
        );

        let binary = build_invocation(
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned(), "session id".to_owned()],
        )
        .unwrap();
        assert_eq!(binary.program, PathBuf::from("/opt/homebrew/bin/codex"));
        assert_eq!(binary.args, ["resume", "session id"]);
        assert!(build_invocation(binary.program.as_path(), &["bad\0arg".to_owned()]).is_err());
    }

    #[test]
    fn terminal_invocation_quotes_plugin_controlled_tokens() {
        let invocation = build_terminal_invocation(
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned(), "id with 'quote'; rm -rf ~".to_owned()],
            Some("/Users/fixture/Project $(touch pwned)"),
        )
        .unwrap();
        assert_eq!(invocation.program, PathBuf::from("/usr/bin/osascript"));
        assert_eq!(invocation.args[0], "-e");
        assert_eq!(
            invocation.args.last().unwrap(),
            "cd -- '/Users/fixture/Project $(touch pwned)' && exec '/opt/homebrew/bin/codex' 'resume' 'id with '\\''quote'\\''; rm -rf ~'"
        );
        assert!(quote_shell_token("bad\0token").is_err());
        assert!(
            build_terminal_invocation(
                Path::new("/opt/homebrew/bin/codex"),
                &["bad\0arg".to_owned()],
                None
            )
            .is_err()
        );

        let app_bundle = build_terminal_invocation(
            Path::new("/Applications/Visual Studio Code.app"),
            &["/Users/fixture/project".to_owned()],
            None,
        )
        .unwrap();
        assert_eq!(
            app_bundle.args.last().unwrap(),
            "exec '/usr/bin/open' '-a' '/Applications/Visual Studio Code.app' '--args' '/Users/fixture/project'"
        );
    }
}
