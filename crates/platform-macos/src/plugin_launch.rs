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
const MAX_APP_SCAN_ENTRIES: usize = 512;
const MAX_APP_SCAN_SUBDIRS: usize = 16;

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

const HOME_PROGRAM_DIRS: &[&str] = &[
    ".local/bin",
    ".cargo/bin",
    "bin",
    ".bun/bin",
    ".opencode/bin",
    ".claude/local",
];

use crate::terminal::{TerminalSelection, command_launch, select_installed_terminal};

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

const KNOWN_APP_BUNDLES: &[(&str, &[&str])] = &[
    ("code", &["Visual Studio Code.app"]),
    ("code-insiders", &["Visual Studio Code - Insiders.app"]),
    ("codium", &["VSCodium.app"]),
    ("cursor", &["Cursor.app"]),
    (
        "idea",
        &[
            "IntelliJ IDEA.app",
            "IntelliJ IDEA CE.app",
            "IntelliJ IDEA Ultimate.app",
            "IntelliJ IDEA Community Edition.app",
        ],
    ),
    (
        "pycharm",
        &[
            "PyCharm.app",
            "PyCharm CE.app",
            "PyCharm Professional.app",
            "PyCharm Community Edition.app",
        ],
    ),
    ("webstorm", &["WebStorm.app"]),
    ("goland", &["GoLand.app"]),
    ("clion", &["CLion.app"]),
    ("rider", &["Rider.app"]),
    ("rustrover", &["RustRover.app"]),
    ("phpstorm", &["PhpStorm.app"]),
    ("datagrip", &["DataGrip.app"]),
    ("rubymine", &["RubyMine.app"]),
    ("codex", &["Codex.app"]),
    ("claude", &["Claude.app"]),
    ("opencode", &["OpenCode.app"]),
];

/// JetBrains products also ship versioned bundles and Toolbox-installed copies
/// whose names carry the product prefix, such as `PyCharm 2025.1.app`.
const JETBRAINS_BUNDLE_PREFIXES: &[(&str, &[&str])] = &[
    ("idea", &["intellij idea"]),
    ("pycharm", &["pycharm"]),
    ("webstorm", &["webstorm"]),
    ("goland", &["goland"]),
    ("clion", &["clion"]),
    ("rider", &["rider"]),
    ("rustrover", &["rustrover"]),
    ("phpstorm", &["phpstorm"]),
    ("datagrip", &["datagrip"]),
    ("rubymine", &["rubymine"]),
];

fn canonical_program_name(program: &str) -> String {
    let lower = program.to_ascii_lowercase();
    match lower.strip_suffix("64") {
        Some(stripped) if !stripped.is_empty() => stripped.to_owned(),
        _ => lower,
    }
}

/// Maps allowlisted plugin program names to their macOS application bundles.
///
/// The legacy Windows-style `*64` aliases reuse the same product mapping as
/// their base command name.
pub fn known_app_bundle_names(program: &str) -> &'static [&'static str] {
    let canonical = canonical_program_name(program);
    KNOWN_APP_BUNDLES
        .iter()
        .find(|(name, _)| *name == canonical)
        .map(|(_, bundles)| *bundles)
        .unwrap_or(&[])
}

fn jetbrains_bundle_prefixes(program: &str) -> &'static [&'static str] {
    let canonical = canonical_program_name(program);
    JETBRAINS_BUNDLE_PREFIXES
        .iter()
        .find(|(name, _)| *name == canonical)
        .map(|(_, prefixes)| *prefixes)
        .unwrap_or(&[])
}

fn bundle_name_matches(prefixes: &[&str], name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(stem) = lower.strip_suffix(".app") else {
        return false;
    };
    prefixes.iter().any(|prefix| stem.starts_with(prefix))
}

fn application_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = home {
        roots.push(home.join("Applications"));
    }
    roots
}

fn sorted_directory_entries(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut paths = entries
        .take(MAX_APP_SCAN_ENTRIES)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn collect_product_bundles_in(directory: &Path, prefixes: &[&str], bundles: &mut Vec<PathBuf>) {
    for path in sorted_directory_entries(directory) {
        if !path.is_dir() || !is_app_bundle(&path) {
            continue;
        }
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if bundle_name_matches(prefixes, name) && !bundles.contains(&path) {
            bundles.push(path);
        }
    }
}

fn scan_product_bundles(root: &Path, prefixes: &[&str]) -> Vec<PathBuf> {
    let mut bundles = Vec::new();
    collect_product_bundles_in(root, prefixes, &mut bundles);
    let entries = sorted_directory_entries(root);
    let mut subdirs = entries
        .into_iter()
        .filter(|path| {
            path.is_dir()
                && !path
                    .file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|name| {
                        name.starts_with('.') || name.to_ascii_lowercase().ends_with(".app")
                    })
                && !is_app_bundle(path)
        })
        .collect::<Vec<_>>();
    subdirs.sort_by_cached_key(|path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        (
            !(name.contains("jetbrains") || name.contains("toolbox")),
            name,
        )
    });
    for subdir in subdirs.into_iter().take(MAX_APP_SCAN_SUBDIRS) {
        collect_product_bundles_in(&subdir, prefixes, &mut bundles);
    }
    bundles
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
    let prefixes = jetbrains_bundle_prefixes(program);
    if !prefixes.is_empty() {
        for root in roots {
            for path in scan_product_bundles(root, prefixes) {
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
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

/// Resolves only command-line executables within explicit search directories.
///
/// Terminal launches must execute a real CLI, so `.app` bundles are never
/// considered. The agent-sessions plugin mirrors these directories when
/// detecting installed CLIs.
pub fn resolve_cli_program_in(program: &str, search_dirs: &[PathBuf]) -> Option<PathBuf> {
    let program = validate_program_name(program).ok()?;
    for directory in search_dirs {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Resolves a plugin program within explicit search directories and app roots.
///
/// Desktop launches without arguments prefer a known `.app` bundle so a
/// same-named CLI on `PATH` cannot shadow the GUI application. Terminal and
/// argument-bearing (CLI) launches search `PATH` first and fall back to the
/// app bundle.
pub fn resolve_program_in(
    program: &str,
    prefer_app_bundle: bool,
    search_dirs: &[PathBuf],
    app_roots: &[PathBuf],
) -> Option<PathBuf> {
    let program = validate_program_name(program).ok()?;
    if prefer_app_bundle && let Some(bundle) = resolve_app_bundle_in(program, app_roots) {
        return Some(bundle);
    }
    resolve_cli_program_in(program, search_dirs)
        .or_else(|| resolve_app_bundle_in(program, app_roots))
}

/// Resolves a plugin program for the current user and request shape.
pub fn resolve_plugin_program(program: &str, prefer_app_bundle: bool) -> Option<PathBuf> {
    let program = validate_program_name(program).ok()?;
    let home = env::var_os("HOME").map(PathBuf::from);
    resolve_program_in(
        program,
        prefer_app_bundle,
        &plugin_program_search_dirs(),
        &application_roots(home.as_deref()),
    )
}

/// Builds the argv used to launch a resolved executable or `.app` bundle.
///
/// Application bundles are opened through `/usr/bin/open -a` without a shell.
/// Non-flag arguments are passed as Launch Services document arguments so an
/// already-running application receives and opens the project path; `-` flags
/// are passed through `--args` after the document arguments. Regular
/// executables keep their structured arguments.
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
        let (flags, documents): (Vec<&String>, Vec<&String>) =
            args.iter().partition(|arg| arg.starts_with('-'));
        for document in documents {
            open_args.push(document.clone());
        }
        if !flags.is_empty() {
            open_args.push("--args".to_owned());
            open_args.extend(flags.into_iter().cloned());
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

/// Builds the `osascript` invocation that runs the target command in
/// `working_directory` using the detected or configured terminal.
///
/// The terminal is selected with the same rules as `open_in_terminal`; iTerm,
/// Ghostty, WezTerm and Terminal.app can run commands (Warp only opens
/// directories), and a missing or unsupported configured terminal returns a
/// clear error instead of being silently replaced.
///
/// For Terminal.app and iTerm every plugin-controlled token is single-quoted
/// for the POSIX shell and the command itself is passed to AppleScript as
/// `argv`, never interpolated into the AppleScript source. Ghostty and WezTerm
/// receive a structured argv with no shell involved.
pub fn build_terminal_invocation(
    executable: &Path,
    args: &[String],
    working_directory: Option<&str>,
) -> Result<PluginInvocation, String> {
    let selection = select_installed_terminal(true)?;
    build_terminal_invocation_for(&selection, executable, args, working_directory)
}

fn build_terminal_invocation_for(
    selection: &TerminalSelection,
    executable: &Path,
    args: &[String],
    working_directory: Option<&str>,
) -> Result<PluginInvocation, String> {
    let launch = build_invocation(executable, args)?;
    let (program, args) = command_launch(
        selection.kind,
        &selection.bundle,
        working_directory,
        &launch.program,
        &launch.args,
    )?;
    Ok(PluginInvocation { program, args })
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SEARCH_DIRS, PluginInvocation, app_bundle_candidates, build_invocation,
        build_terminal_invocation_for, bundle_name_matches, jetbrains_bundle_prefixes,
        known_app_bundle_names, program_search_dirs, quote_shell_token, resolve_app_bundle_in,
        resolve_cli_program_in, resolve_program_in, validate_program_name,
    };
    use crate::terminal::{TerminalKind, TerminalSelection};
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
        for relative in [
            ".local/bin",
            ".cargo/bin",
            "bin",
            ".bun/bin",
            ".opencode/bin",
            ".claude/local",
        ] {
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
    fn app_bundle_candidates_cover_all_ide_products_and_64_aliases() {
        let apps = Path::new("/Applications");
        for (program, bundle) in [
            ("code", "Visual Studio Code.app"),
            ("code-insiders", "Visual Studio Code - Insiders.app"),
            ("codium", "VSCodium.app"),
            ("idea", "IntelliJ IDEA.app"),
            ("idea64", "IntelliJ IDEA.app"),
            ("pycharm", "PyCharm.app"),
            ("pycharm64", "PyCharm.app"),
            ("webstorm", "WebStorm.app"),
            ("webstorm64", "WebStorm.app"),
            ("goland", "GoLand.app"),
            ("goland64", "GoLand.app"),
            ("clion", "CLion.app"),
            ("clion64", "CLion.app"),
            ("rider", "Rider.app"),
            ("rider64", "Rider.app"),
            ("rustrover", "RustRover.app"),
            ("rustrover64", "RustRover.app"),
            ("phpstorm", "PhpStorm.app"),
            ("phpstorm64", "PhpStorm.app"),
            ("datagrip", "DataGrip.app"),
            ("datagrip64", "DataGrip.app"),
            ("rubymine", "RubyMine.app"),
            ("rubymine64", "RubyMine.app"),
        ] {
            assert_eq!(
                app_bundle_candidates(program, None).first(),
                Some(&apps.join(bundle)),
                "{program}"
            );
        }

        let pycharm = known_app_bundle_names("pycharm");
        assert!(pycharm.contains(&"PyCharm CE.app"));
        assert!(pycharm.contains(&"PyCharm Community Edition.app"));
        assert_eq!(known_app_bundle_names("pycharm64"), pycharm);
        let idea = known_app_bundle_names("idea");
        assert!(idea.contains(&"IntelliJ IDEA CE.app"));
        assert_eq!(known_app_bundle_names("idea64"), idea);
        assert!(known_app_bundle_names("unknown-tool").is_empty());
        assert!(app_bundle_candidates("pycharm64", Some(Path::new("/Users/fixture"))).len() > 1);
    }

    #[test]
    fn bundle_prefix_matching_is_bounded_and_product_specific() {
        let pycharm = jetbrains_bundle_prefixes("pycharm64");
        assert_eq!(pycharm, jetbrains_bundle_prefixes("pycharm"));
        assert_eq!(pycharm, ["pycharm"]);
        assert!(bundle_name_matches(pycharm, "PyCharm.app"));
        assert!(bundle_name_matches(pycharm, "PyCharm CE.app"));
        assert!(bundle_name_matches(pycharm, "PyCharm 2025.1.app"));
        assert!(bundle_name_matches(pycharm, "PyCharm Professional.app"));
        assert!(!bundle_name_matches(pycharm, "IntelliJ IDEA 2025.1.app"));
        assert!(!bundle_name_matches(pycharm, "WebStorm.app"));
        assert!(!bundle_name_matches(pycharm, "PyCharm 2025.1"));
        assert!(!bundle_name_matches(pycharm, "VSCodium.app"));

        let idea = jetbrains_bundle_prefixes("idea64");
        assert!(bundle_name_matches(idea, "IntelliJ IDEA 2025.2.app"));
        assert!(bundle_name_matches(idea, "IntelliJ IDEA CE.app"));
        assert!(!bundle_name_matches(idea, "PyCharm CE.app"));

        let webstorm = jetbrains_bundle_prefixes("webstorm64");
        assert!(bundle_name_matches(webstorm, "WebStorm 2025.1.app"));
        assert!(!bundle_name_matches(webstorm, "IntelliJ IDEA.app"));

        assert!(jetbrains_bundle_prefixes("code").is_empty());
        assert!(jetbrains_bundle_prefixes("unknown").is_empty());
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
                    "/Users/fixture/My Project".to_owned(),
                    "--args".to_owned(),
                    "--reuse-window".to_owned(),
                ]
            )
        );

        let document_only = build_invocation(
            bundle,
            &[
                "/Users/fixture/project-a".to_owned(),
                "/Users/fixture/project-b".to_owned(),
            ],
        )
        .unwrap();
        assert_eq!(
            document_only.args,
            vec![
                "-a".to_owned(),
                "/Applications/Visual Studio Code.app".to_owned(),
                "/Users/fixture/project-a".to_owned(),
                "/Users/fixture/project-b".to_owned(),
            ]
        );

        let flags_only = build_invocation(bundle, &["--new-window".to_owned()]).unwrap();
        assert_eq!(
            flags_only.args,
            vec![
                "-a".to_owned(),
                "/Applications/Visual Studio Code.app".to_owned(),
                "--args".to_owned(),
                "--new-window".to_owned(),
            ]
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
    fn desktop_launch_prefers_known_app_bundle_over_same_named_path_cli() {
        let root = env::temp_dir().join(format!("pipit-program-order-{}", process::id()));
        let bin = root.join("bin");
        let apps = root.join("Applications");
        let empty_apps = root.join("EmptyApplications");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(apps.join("Codex.app/Contents")).unwrap();
        fs::write(apps.join("Codex.app/Contents/Info.plist"), b"<plist/>").unwrap();
        fs::create_dir_all(&empty_apps).unwrap();
        fs::write(bin.join("codex"), b"#!/bin/sh\n").unwrap();

        let search_dirs = vec![bin.clone()];
        let app_roots = vec![apps.clone()];
        assert_eq!(
            resolve_program_in("codex", true, &search_dirs, &app_roots),
            Some(apps.join("Codex.app"))
        );
        assert_eq!(
            resolve_program_in("codex", false, &search_dirs, &app_roots),
            Some(bin.join("codex"))
        );
        assert_eq!(
            resolve_program_in(
                "codex",
                true,
                &search_dirs,
                std::slice::from_ref(&empty_apps)
            ),
            Some(bin.join("codex"))
        );
        assert!(resolve_program_in("../codex", true, &search_dirs, &app_roots).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_resolution_never_returns_app_bundles() {
        let root = env::temp_dir().join(format!("pipit-cli-order-{}", process::id()));
        let bin = root.join("bin");
        let apps = root.join("Applications");
        let app_roots = vec![apps.clone()];
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(apps.join("Codex.app/Contents")).unwrap();
        fs::write(apps.join("Codex.app/Contents/Info.plist"), b"<plist/>").unwrap();
        fs::write(bin.join("codex"), b"#!/bin/sh\n").unwrap();

        assert_eq!(
            resolve_cli_program_in("codex", std::slice::from_ref(&bin)),
            Some(bin.join("codex"))
        );
        assert_eq!(
            resolve_cli_program_in("codex", std::slice::from_ref(&apps)),
            None
        );
        assert_eq!(
            resolve_program_in("codex", false, std::slice::from_ref(&apps), &app_roots),
            Some(apps.join("Codex.app"))
        );
        assert!(resolve_cli_program_in("../codex", &[bin]).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn idea_resolution_finds_versioned_and_toolbox_bundles() {
        let root = env::temp_dir().join(format!("pipit-idea-bundles-{}", process::id()));
        let versioned = root.join("Applications/IntelliJ IDEA 2025.2.app");
        let toolbox = root.join("Applications/JetBrains Toolbox/IntelliJ IDEA Ultimate.app");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(versioned.join("Contents")).unwrap();
        fs::write(versioned.join("Contents/Info.plist"), b"<plist/>").unwrap();
        fs::create_dir_all(toolbox.join("Contents")).unwrap();
        fs::write(toolbox.join("Contents/Info.plist"), b"<plist/>").unwrap();

        let roots = [root.join("Applications")];
        assert_eq!(resolve_app_bundle_in("idea", &roots), Some(versioned));
        let _ = fs::remove_dir_all(root.join("Applications/IntelliJ IDEA 2025.2.app"));
        assert_eq!(resolve_app_bundle_in("idea64", &roots), Some(toolbox));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn product_resolution_finds_versioned_and_toolbox_bundles_for_all_jetbrains_products() {
        let root = env::temp_dir().join(format!("pipit-jetbrains-bundles-{}", process::id()));
        let versioned = root.join("Applications/PyCharm 2025.1.app");
        let webstorm = root.join("Applications/WebStorm 2025.1.app");
        let toolbox = root.join("Applications/JetBrains Toolbox/PyCharm Professional.app");
        let unrelated = root.join("Applications/IntelliJ IDEA 2025.2.app");
        let _ = fs::remove_dir_all(&root);
        for bundle in [&versioned, &webstorm, &toolbox, &unrelated] {
            fs::create_dir_all(bundle.join("Contents")).unwrap();
            fs::write(bundle.join("Contents/Info.plist"), b"<plist/>").unwrap();
        }

        let roots = [root.join("Applications")];
        assert_eq!(
            resolve_app_bundle_in("pycharm64", &roots),
            Some(versioned.clone())
        );
        assert_eq!(resolve_app_bundle_in("webstorm64", &roots), Some(webstorm));
        assert!(resolve_app_bundle_in("goland", &roots).is_none());
        assert!(resolve_app_bundle_in("rider64", &roots).is_none());

        let _ = fs::remove_dir_all(&versioned);
        assert_eq!(resolve_app_bundle_in("pycharm", &roots), Some(toolbox));
        let _ = fs::remove_dir_all(&root);
    }

    fn terminal_selection(kind: TerminalKind) -> TerminalSelection {
        TerminalSelection {
            kind,
            bundle: PathBuf::from("/Applications/iTerm.app"),
        }
    }

    #[test]
    fn terminal_invocation_quotes_plugin_controlled_tokens() {
        let terminal = terminal_selection(TerminalKind::Terminal);
        let invocation = build_terminal_invocation_for(
            &terminal,
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned(), "id with 'quote'; rm -rf ~".to_owned()],
            Some("/Users/fixture/Project $(touch pwned)"),
        )
        .unwrap();
        assert_eq!(invocation.program, PathBuf::from("/usr/bin/osascript"));
        assert_eq!(invocation.args[0], "-e");
        assert!(invocation.args[1].contains("tell application \"Terminal\""));
        assert_eq!(
            invocation.args.last().unwrap(),
            "cd -- '/Users/fixture/Project $(touch pwned)' && exec '/opt/homebrew/bin/codex' 'resume' 'id with '\\''quote'\\''; rm -rf ~'"
        );
        assert!(quote_shell_token("bad\0token").is_err());
        assert!(
            build_terminal_invocation_for(
                &terminal,
                Path::new("/opt/homebrew/bin/codex"),
                &["bad\0arg".to_owned()],
                None
            )
            .is_err()
        );

        let app_bundle = build_terminal_invocation_for(
            &terminal,
            Path::new("/Applications/Visual Studio Code.app"),
            &["/Users/fixture/project".to_owned()],
            None,
        )
        .unwrap();
        assert_eq!(
            app_bundle.args.last().unwrap(),
            "exec '/usr/bin/open' '-a' '/Applications/Visual Studio Code.app' '/Users/fixture/project'"
        );
    }

    #[test]
    fn terminal_invocation_uses_iterm_script_and_rejects_warp_commands() {
        let iterm = build_terminal_invocation_for(
            &terminal_selection(TerminalKind::Iterm),
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned()],
            None,
        )
        .unwrap();
        assert_eq!(iterm.program, PathBuf::from("/usr/bin/osascript"));
        assert!(iterm.args[1].contains("tell application \"iTerm\""));
        assert!(iterm.args[1].contains("write text (item 1 of argv)"));
        assert_eq!(
            iterm.args.last().unwrap(),
            "exec '/opt/homebrew/bin/codex' 'resume'"
        );

        let warp = build_terminal_invocation_for(
            &terminal_selection(TerminalKind::Warp),
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned()],
            None,
        )
        .unwrap_err();
        assert!(warp.contains("Warp.app"));
        assert!(!warp.contains("use Terminal.app or iTerm.app"));
    }

    #[test]
    fn terminal_invocation_launches_ghostty_and_wezterm_commands() {
        let ghostty = build_terminal_invocation_for(
            &TerminalSelection {
                kind: TerminalKind::Ghostty,
                bundle: PathBuf::from("/Applications/Ghostty.app"),
            },
            Path::new("/opt/homebrew/bin/codex"),
            &["resume".to_owned(), "session id".to_owned()],
            Some("/Users/fixture/My Project"),
        )
        .unwrap();
        assert_eq!(ghostty.program, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            ghostty.args,
            vec![
                "-na",
                "/Applications/Ghostty.app",
                "--args",
                "--working-directory=/Users/fixture/My Project",
                "-e",
                "/opt/homebrew/bin/codex",
                "resume",
                "session id",
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
        );

        let wezterm = build_terminal_invocation_for(
            &TerminalSelection {
                kind: TerminalKind::WezTerm,
                bundle: PathBuf::from("/Applications/WezTerm.app"),
            },
            Path::new("/opt/homebrew/bin/claude"),
            &["--resume".to_owned(), "abc".to_owned()],
            Some("/Users/fixture/My Project"),
        )
        .unwrap();
        assert_eq!(
            wezterm.program,
            PathBuf::from("/Applications/WezTerm.app/Contents/MacOS/wezterm")
        );
        assert_eq!(
            wezterm.args,
            vec![
                "start",
                "--cwd",
                "/Users/fixture/My Project",
                "--",
                "/opt/homebrew/bin/claude",
                "--resume",
                "abc",
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
        );
    }
}
