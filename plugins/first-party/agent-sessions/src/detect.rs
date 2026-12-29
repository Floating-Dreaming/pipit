//! Installed-target detection for terminals, IDEs and agent programs.
//!
//! The native worker runs on the user's machine and may inspect local paths
//! (see ADR-0058). Every probe goes through [`SystemProbe`] so the candidate
//! rules stay pure and can be unit tested for both platforms on either host.

use std::path::{Path, PathBuf};

const MAX_PROGRAM_NAME_BYTES: usize = 128;
const MAX_SEARCH_DIRS: usize = 64;
const MAX_PATH_ENTRIES: usize = 64;
const MAX_WINDOWS_CANDIDATES: usize = 64;
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.PS1";

const MACOS_FALLBACK_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];

const MACOS_HOME_DIRS: &[&str] = &[
    ".local/bin",
    ".cargo/bin",
    "bin",
    ".bun/bin",
    ".opencode/bin",
    ".claude/local",
];

/// macOS terminals that can run a command in a new window, in the host's
/// command-launch order. Warp stays directory-only and is never selected for
/// terminal-mode commands.
const MACOS_COMMAND_TERMINALS: &[MacTerminalKind] = &[
    MacTerminalKind::Iterm,
    MacTerminalKind::Ghostty,
    MacTerminalKind::WezTerm,
    MacTerminalKind::Terminal,
];

const MAX_MACOS_BUNDLE_CANDIDATES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacTerminalKind {
    Iterm,
    Ghostty,
    WezTerm,
    Terminal,
    Warp,
}

impl MacTerminalKind {
    fn program(self) -> &'static str {
        match self {
            Self::Iterm => "iterm.app",
            Self::Ghostty => "ghostty.app",
            Self::WezTerm => "wezterm.app",
            Self::Terminal => "terminal.app",
            Self::Warp => "warp.app",
        }
    }

    fn bundle_names(self) -> &'static [&'static str] {
        match self {
            Self::Iterm => &["iTerm.app", "iTerm2.app"],
            Self::Ghostty => &["Ghostty.app"],
            Self::WezTerm => &["WezTerm.app"],
            Self::Terminal => &["Terminal.app"],
            Self::Warp => &["Warp.app"],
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
            Self::Iterm | Self::Ghostty | Self::WezTerm | Self::Warp => &[],
        }
    }

    fn can_run_commands(self) -> bool {
        !matches!(self, Self::Warp)
    }

    fn from_name(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        match lower.strip_suffix(".app").unwrap_or(&lower) {
            "terminal" => Some(Self::Terminal),
            "iterm" | "iterm2" => Some(Self::Iterm),
            "ghostty" => Some(Self::Ghostty),
            "wezterm" => Some(Self::WezTerm),
            "warp" => Some(Self::Warp),
            _ => None,
        }
    }

    fn candidate_bundles(self, home: Option<&Path>) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut push_root = |root: PathBuf| {
            if roots.len() < MAX_MACOS_BUNDLE_CANDIDATES && !roots.contains(&root) {
                roots.push(root);
            }
        };
        for root in self.system_roots() {
            push_root(PathBuf::from(root));
        }
        push_root(PathBuf::from("/Applications"));
        if let Some(home) = home {
            push_root(home.join("Applications"));
        }
        let mut bundles = Vec::new();
        for root in roots {
            for name in self.bundle_names() {
                let path = root.join(name);
                if bundles.len() < MAX_MACOS_BUNDLE_CANDIDATES && !bundles.contains(&path) {
                    bundles.push(path);
                }
            }
        }
        bundles
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Platform {
    Windows,
    MacOs,
}

impl Platform {
    pub(crate) fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Windows
        }
    }
}

/// Filesystem/environment access used by the detectors.
pub(crate) trait SystemProbe {
    fn env(&self, key: &str) -> Option<String>;
    fn is_file(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
}

/// Probe backed by the real process environment and filesystem.
pub(crate) struct RealProbe;

impl SystemProbe for RealProbe {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|value| !value.is_empty())
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
}

pub(crate) fn validate_program_name(program: &str) -> Option<&str> {
    if program.chars().any(char::is_control) {
        return None;
    }
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_PROGRAM_NAME_BYTES
        || trimmed.contains(['/', '\\', '*', '?', ':', '"', '\0'])
        || trimmed.contains("..")
    {
        None
    } else {
        Some(trimmed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DetectedProgram {
    pub(crate) program: String,
    pub(crate) path: PathBuf,
}

impl DetectedProgram {
    pub(crate) fn label(&self) -> String {
        program_label(&self.program).to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalSource {
    Auto,
    Env,
}

impl TerminalSource {
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动检测",
            Self::Env => "PIPIT_TERMINAL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CurrentTerminal {
    pub(crate) label: String,
    pub(crate) source: TerminalSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Detection {
    pub(crate) terminals: Vec<DetectedProgram>,
    pub(crate) ides: Vec<DetectedProgram>,
    current_terminal: Option<CurrentTerminal>,
}

impl Detection {
    pub(crate) fn detect(platform: Platform, probe: &dyn SystemProbe) -> Self {
        let detector = ProgramDetector::new(platform, probe);
        let (terminals, current_terminal) = match platform {
            Platform::Windows => {
                let terminals: Vec<DetectedProgram> = ["wt", "pwsh", "powershell", "cmd"]
                    .into_iter()
                    .filter_map(|program| {
                        detector
                            .resolve_windows(program)
                            .map(|path| DetectedProgram {
                                program: program.to_owned(),
                                path,
                            })
                    })
                    .collect();
                let current = terminals.first().map(|terminal| CurrentTerminal {
                    label: terminal.label(),
                    source: TerminalSource::Auto,
                });
                (terminals, current)
            }
            Platform::MacOs => {
                let terminals = macos_terminals(probe);
                let current = match macos_terminal_override(probe) {
                    Some(terminal) => Some(CurrentTerminal {
                        label: terminal.label(),
                        source: TerminalSource::Env,
                    }),
                    None => terminals.first().map(|terminal| CurrentTerminal {
                        label: terminal.label(),
                        source: TerminalSource::Auto,
                    }),
                };
                (terminals, current)
            }
        };
        let ides = ["code", "cursor"]
            .into_iter()
            .filter_map(|program| {
                detector
                    .resolve_program(program, false)
                    .map(|path| DetectedProgram {
                        program: program.to_owned(),
                        path,
                    })
            })
            .collect();
        Self {
            terminals,
            ides,
            current_terminal,
        }
    }

    /// Label of the terminal the host would use for a command launch,
    /// including a valid `PIPIT_TERMINAL` override.
    pub(crate) fn terminal_label(&self) -> Option<String> {
        self.current_terminal
            .as_ref()
            .map(|terminal| terminal.label.clone())
    }

    pub(crate) fn current_terminal_summary(&self) -> String {
        match &self.current_terminal {
            Some(terminal) => format!("{}（{}）", terminal.label, terminal.source.label()),
            None => "未检测到".to_owned(),
        }
    }

    pub(crate) fn terminal_summary(&self) -> String {
        summary_of(&self.terminals)
    }

    pub(crate) fn ide_summary(&self) -> String {
        summary_of(&self.ides)
    }
}

fn summary_of(programs: &[DetectedProgram]) -> String {
    if programs.is_empty() {
        "未检测到".to_owned()
    } else {
        programs
            .iter()
            .map(DetectedProgram::label)
            .collect::<Vec<_>>()
            .join("、")
    }
}

fn macos_home(probe: &dyn SystemProbe) -> Option<PathBuf> {
    probe
        .env("HOME")
        .filter(|home| home.starts_with('/'))
        .map(PathBuf::from)
}

fn is_macos_bundle(probe: &dyn SystemProbe, path: &Path) -> bool {
    probe.is_dir(path) && probe.is_file(&path.join("Contents/Info.plist"))
}

fn installed_macos_bundle(
    probe: &dyn SystemProbe,
    kind: MacTerminalKind,
) -> Option<DetectedProgram> {
    let home = macos_home(probe);
    kind.candidate_bundles(home.as_deref())
        .into_iter()
        .find(|path| is_macos_bundle(probe, path))
        .map(|path| DetectedProgram {
            program: kind.program().to_owned(),
            path,
        })
}

/// Mirrors `pipit_platform_macos::terminal::select_terminal(.., require_command
/// = true)`: a `PIPIT_TERMINAL` value (terminal name or absolute `.app`
/// path) wins when it points to an installed terminal that can run commands;
/// otherwise the first installed terminal in iTerm → Ghostty → WezTerm →
/// Terminal.app order is used. Warp only opens directories.
fn macos_terminal_override(probe: &dyn SystemProbe) -> Option<DetectedProgram> {
    let value = probe.env("PIPIT_TERMINAL")?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.contains('/') || value.contains('\\') {
        let expanded = if let Some(rest) = value.strip_prefix("~/") {
            let home = macos_home(probe)?;
            format!("{}/{rest}", home.to_string_lossy().trim_end_matches('/'))
        } else {
            value.to_owned()
        };
        if !expanded.starts_with('/') {
            return None;
        }
        let path = PathBuf::from(expanded);
        let kind = MacTerminalKind::from_name(path.file_stem()?.to_str()?)?;
        if !kind.can_run_commands() || !is_macos_bundle(probe, &path) {
            return None;
        }
        Some(DetectedProgram {
            program: kind.program().to_owned(),
            path,
        })
    } else {
        let kind = MacTerminalKind::from_name(value)?;
        if !kind.can_run_commands() {
            return None;
        }
        installed_macos_bundle(probe, kind)
    }
}

/// Detects macOS terminals that can run a command in a new window, in the
/// host's command-launch order: iTerm → Ghostty → WezTerm → Terminal.app.
/// Scanning roots and the `Contents/Info.plist` check match the host.
fn macos_terminals(probe: &dyn SystemProbe) -> Vec<DetectedProgram> {
    MACOS_COMMAND_TERMINALS
        .iter()
        .filter_map(|kind| installed_macos_bundle(probe, *kind))
        .collect()
}

/// Resolves program names against the installations of one platform.
pub(crate) struct ProgramDetector<'a> {
    platform: Platform,
    probe: &'a dyn SystemProbe,
}

impl<'a> ProgramDetector<'a> {
    pub(crate) fn new(platform: Platform, probe: &'a dyn SystemProbe) -> Self {
        Self { platform, probe }
    }

    /// Resolves only command-line executables; macOS `.app` bundles are never
    /// accepted because terminal mode must execute a CLI.
    pub(crate) fn resolve_cli(&self, program: &str) -> Option<PathBuf> {
        let program = validate_program_name(program)?;
        match self.platform {
            Platform::Windows => self.resolve_windows(program),
            Platform::MacOs => self.search_macos_dirs(program),
        }
    }

    /// Resolves a program like the host does. On macOS a `.app` bundle is
    /// preferred for desktop launches and used as a fallback for argument
    /// launches such as opening a project in an IDE.
    pub(crate) fn resolve_program(
        &self,
        program: &str,
        prefer_app_bundle: bool,
    ) -> Option<PathBuf> {
        let program = validate_program_name(program)?;
        match self.platform {
            Platform::Windows => self.resolve_windows(program),
            Platform::MacOs => {
                if prefer_app_bundle && let Some(bundle) = self.resolve_app_bundle(program) {
                    return Some(bundle);
                }
                self.search_macos_dirs(program)
                    .or_else(|| self.resolve_app_bundle(program))
            }
        }
    }

    /// Resolves a desktop application program. macOS prefers `.app` bundles;
    /// Windows accepts only `.exe` targets so CLI shims (`.cmd`, `.bat`,
    /// `.ps1` or extension-less wrappers) are never launched as a desktop app.
    pub(crate) fn resolve_desktop(&self, program: &str) -> Option<PathBuf> {
        let program = validate_program_name(program)?;
        match self.platform {
            Platform::Windows => self.resolve_windows_desktop(program),
            Platform::MacOs => self.resolve_program(program, true),
        }
    }

    fn resolve_windows_desktop(&self, program: &str) -> Option<PathBuf> {
        let trimmed = program.trim();
        let lower = trimmed.to_ascii_lowercase();
        let exe_name = if lower.ends_with(".exe") {
            trimmed.to_owned()
        } else if Path::new(trimmed).extension().is_some() {
            return None;
        } else {
            format!("{trimmed}.exe")
        };
        if let Some(path) = self.probe.env("PATH") {
            for directory in path
                .split(';')
                .map(str::trim)
                .map(|directory| directory.trim_matches('"'))
                .filter(|directory| !directory.is_empty())
                .take(MAX_PATH_ENTRIES)
            {
                let candidate = Path::new(directory).join(&exe_name);
                if self.probe.is_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        known_windows_program_candidates(trimmed, |key| self.probe.env(key))
            .into_iter()
            .filter(|candidate| {
                candidate
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            })
            .find(|candidate| self.probe.is_file(candidate))
    }

    fn resolve_windows(&self, program: &str) -> Option<PathBuf> {
        let mut names = vec![program.to_owned()];
        if Path::new(program).extension().is_none() {
            let pathext = self
                .probe
                .env("PATHEXT")
                .unwrap_or_else(|| DEFAULT_PATHEXT.to_owned());
            for extension in pathext
                .split(';')
                .map(str::trim)
                .filter(|extension| !extension.is_empty())
                .take(8)
            {
                names.push(format!("{program}{}", extension.to_ascii_lowercase()));
            }
        }
        if let Some(path) = self.probe.env("PATH") {
            for directory in path
                .split(';')
                .map(str::trim)
                .map(|directory| directory.trim_matches('"'))
                .filter(|directory| !directory.is_empty())
                .take(MAX_PATH_ENTRIES)
            {
                let directory = Path::new(directory);
                for name in &names {
                    let candidate = directory.join(name);
                    if self.probe.is_file(&candidate) {
                        return Some(candidate);
                    }
                }
            }
        }
        known_windows_program_candidates(program, |key| self.probe.env(key))
            .into_iter()
            .find(|candidate| self.probe.is_file(candidate))
    }

    fn macos_search_dirs(&self) -> Vec<PathBuf> {
        let mut directories = Vec::new();
        if let Some(path) = self.probe.env("PATH") {
            for directory in path
                .split(':')
                .map(str::trim)
                .filter(|directory| directory.starts_with('/'))
                .take(MAX_PATH_ENTRIES)
            {
                push_unique_bounded(&mut directories, PathBuf::from(directory));
            }
        }
        for directory in MACOS_FALLBACK_DIRS {
            push_unique_bounded(&mut directories, PathBuf::from(directory));
        }
        if let Some(home) = self.probe.env("HOME").filter(|home| home.starts_with('/')) {
            let home = PathBuf::from(home);
            for relative in MACOS_HOME_DIRS {
                push_unique_bounded(&mut directories, home.join(relative));
            }
        }
        directories
    }

    fn search_macos_dirs(&self, program: &str) -> Option<PathBuf> {
        self.macos_search_dirs()
            .into_iter()
            .map(|directory| directory.join(program))
            .find(|candidate| self.probe.is_file(candidate))
    }

    fn macos_app_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(home) = self.probe.env("HOME").filter(|home| home.starts_with('/')) {
            roots.push(PathBuf::from(home).join("Applications"));
        }
        roots
    }

    fn resolve_app_bundle(&self, program: &str) -> Option<PathBuf> {
        let bundles = known_macos_app_bundles(program);
        if bundles.is_empty() {
            return None;
        }
        for root in self.macos_app_roots() {
            for bundle in bundles {
                let path = root.join(bundle);
                if self.probe.is_dir(&path) && self.probe.is_file(&path.join("Contents/Info.plist"))
                {
                    return Some(path);
                }
            }
        }
        None
    }
}

fn push_unique_bounded(directories: &mut Vec<PathBuf>, directory: PathBuf) {
    if directories.len() < MAX_SEARCH_DIRS && !directories.contains(&directory) {
        directories.push(directory);
    }
}

fn known_macos_app_bundles(program: &str) -> &'static [&'static str] {
    match program.to_ascii_lowercase().as_str() {
        "code" => &["Visual Studio Code.app"],
        "code-insiders" => &["Visual Studio Code - Insiders.app"],
        "codium" => &["VSCodium.app"],
        "cursor" => &["Cursor.app"],
        "codex" => &["Codex.app"],
        "claude" => &["Claude.app"],
        "opencode" | "opencode-desktop" => &["OpenCode.app"],
        _ => &[],
    }
}

/// Known Windows installation paths for the terminals, IDEs and agent CLIs
/// this plugin can launch. Mirrors `known_windows_program_candidates` in the
/// host kernel so detection and actual launch resolution agree.
pub(crate) fn known_windows_program_candidates(
    program: &str,
    env: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let lower = program.to_ascii_lowercase();
    let base = ["exe", "cmd", "bat", "com", "ps1"]
        .iter()
        .find_map(|extension| lower.strip_suffix(&format!(".{extension}")))
        .unwrap_or(lower.as_str());
    let exe_name = format!("{base}.exe");
    let cmd_name = format!("{base}.cmd");
    let mut candidates = Vec::new();
    let mut push = |path: PathBuf| {
        if candidates.len() < MAX_WINDOWS_CANDIDATES && !candidates.contains(&path) {
            candidates.push(path);
        }
    };
    if let Some(local) = env("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        push(local.join("Programs").join(&exe_name));
        push(local.join("Programs").join(base).join(&exe_name));
        push(local.join("Microsoft").join("WindowsApps").join(&exe_name));
        match base {
            "code" => {
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("Code.exe"),
                );
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("bin")
                        .join("code.cmd"),
                );
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("bin")
                        .join("code.exe"),
                );
            }
            "code-insiders" => {
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code Insiders")
                        .join("Code - Insiders.exe"),
                );
            }
            "codium" => {
                push(local.join("Programs").join("VSCodium").join("VSCodium.exe"));
            }
            "cursor" => {
                push(local.join("Programs").join("cursor").join("Cursor.exe"));
                push(
                    local
                        .join("Programs")
                        .join("cursor")
                        .join("resources")
                        .join("app")
                        .join("bin")
                        .join("cursor.cmd"),
                );
            }
            _ => {}
        }
    }
    if let Some(program_files) = env("PROGRAMFILES") {
        let root = PathBuf::from(program_files);
        match base {
            "code" => push(root.join("Microsoft VS Code").join("Code.exe")),
            "code-insiders" => push(
                root.join("Microsoft VS Code Insiders")
                    .join("Code - Insiders.exe"),
            ),
            "codium" => push(root.join("VSCodium").join("VSCodium.exe")),
            "cursor" => push(root.join("Cursor").join("Cursor.exe")),
            "pwsh" => {
                push(root.join("PowerShell").join("7").join("pwsh.exe"));
                push(root.join("PowerShell").join("7-preview").join("pwsh.exe"));
            }
            _ => {}
        }
    }
    if let Some(system_root) = env("SYSTEMROOT") {
        let root = PathBuf::from(system_root);
        match base {
            "cmd" => push(root.join("System32").join("cmd.exe")),
            "powershell" => push(
                root.join("System32")
                    .join("WindowsPowerShell")
                    .join("v1.0")
                    .join("powershell.exe"),
            ),
            _ => {}
        }
    }
    if let Some(app_data) = env("APPDATA") {
        let npm = PathBuf::from(app_data).join("npm");
        push(npm.join(&cmd_name));
        push(npm.join(&exe_name));
        push(npm.join(base));
    }
    if let Some(profile) = env("USERPROFILE") {
        let profile = PathBuf::from(profile);
        push(profile.join(".local").join("bin").join(&exe_name));
        push(profile.join(".local").join("bin").join(base));
        push(profile.join(".opencode").join("bin").join(&exe_name));
        push(profile.join(".bun").join("bin").join(&exe_name));
        push(profile.join(".cargo").join("bin").join(&exe_name));
        push(profile.join(".claude").join("local").join(&exe_name));
    }
    candidates
}

pub(crate) fn program_label(program: &str) -> &str {
    let lower = program.to_ascii_lowercase();
    match lower.as_str() {
        "wt" | "wt.exe" => "Windows Terminal",
        "pwsh" | "pwsh.exe" => "PowerShell 7",
        "powershell" | "powershell.exe" => "Windows PowerShell",
        "cmd" | "cmd.exe" => "命令提示符",
        "terminal.app" => "Terminal.app",
        "iterm.app" | "iterm2.app" => "iTerm.app",
        "ghostty.app" => "Ghostty.app",
        "wezterm.app" => "WezTerm.app",
        "warp.app" => "Warp.app",
        "code" | "code.exe" => "VS Code",
        "code-insiders" => "VS Code Insiders",
        "codium" => "VSCodium",
        "cursor" | "cursor.exe" => "Cursor",
        "codex" => "Codex CLI",
        "claude" => "Claude Code CLI",
        "opencode" => "OpenCode CLI",
        _ => program,
    }
}
