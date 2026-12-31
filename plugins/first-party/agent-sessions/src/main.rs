mod detect;

use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

use detect::{Detection, Platform, ProgramDetector, RealProbe, SystemProbe, program_label};
use pipit_plugin_sdk::detail::{
    MAX_DETAIL_BYTES, MAX_DETAIL_ITEMS_PER_QUERY, MAX_DETAIL_NOTICE_BYTES,
    MAX_DETAIL_SUBTITLE_BYTES, MAX_DETAIL_TITLE_BYTES, MAX_DETAIL_VALUE_BYTES,
};
use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, DetailBlock, DynamicActionSpec, DynamicDetail,
    DynamicDetailAction, NoticeTone, PipitPlugin, QueryItem, QueryRequest, host,
};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Session scans issue a host RPC per file (up to 120 files per agent), so
/// they must not repeat while the user is typing. The supervisor idle-exits
/// the worker after 30 s, so the next launcher use starts from a fresh scan
/// anyway; keeping the scan cache for the same 30 s means a warm worker scans
/// each agent once instead of every 5 s.
const SCAN_TTL: Duration = Duration::from_secs(30);
/// Installed terminal/IDE targets and configured launch programs change
/// rarely; the worker caches the resolved profile between queries. Saving a
/// plugin setting unloads plugin workers, so the cache is dropped on change.
const PROFILE_TTL: Duration = Duration::from_secs(30);
const RESUME_STATUS_FALLBACK_MAX_BYTES: usize = 512;
const MAX_SCAN_FILES_PER_AGENT: usize = 120;
const MAX_SESSION_PREFIX_BYTES: u32 = 64 * 1024;
const MAX_SESSION_INDEX_BYTES: u32 = 256 * 1024;
const MAX_TITLE_CHARS: usize = 120;
const MAX_TITLE_BYTES: usize = 256;
const MAX_SUBTITLE_BYTES: usize = 512;
const MAX_QUERY_ID_BYTES: usize = 128;
const MAX_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;
/// OpenCode stores its SQLite database under the platform data directory:
/// `%APPDATA%\opencode` on Windows, `~/Library/Application Support/opencode`
/// on macOS and `~/.local/share/opencode` on Linux/XDG. Each candidate is
/// declared exactly in `[permissions] filesystem_read`; missing candidates are
/// skipped by the host path resolver.
const OPENCODE_DB_PATHS: &[&str] = &[
    #[cfg(target_os = "windows")]
    "~/AppData/Roaming/opencode/opencode.db",
    #[cfg(target_os = "macos")]
    "~/Library/Application Support/opencode/opencode.db",
    "~/.local/share/opencode/opencode.db",
];
const OPENCODE_LEGACY_SESSION_DIRS: &[&str] = &[
    #[cfg(target_os = "windows")]
    "~/AppData/Roaming/opencode/storage/session",
    #[cfg(target_os = "macos")]
    "~/Library/Application Support/opencode/storage/session",
    "~/.local/share/opencode/storage/session",
];
const MAX_OPENCODE_SESSIONS: usize = 400;
const OPENCODE_DB_BUSY_TIMEOUT_MS: u64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Agent {
    Codex,
    Claude,
    OpenCode,
}

impl Agent {
    const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::OpenCode];

    fn index(self) -> usize {
        match self {
            Self::Codex => 0,
            Self::Claude => 1,
            Self::OpenCode => 2,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::OpenCode => "opencode",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::OpenCode => "OpenCode",
        }
    }

    fn from_id(value: &str) -> Option<Self> {
        match value {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    fn mode_setting(self) -> &'static str {
        match self {
            Self::Codex => "codex_mode",
            Self::Claude => "claude_mode",
            Self::OpenCode => "opencode_mode",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Session {
    agent: Agent,
    id: String,
    title: String,
    working_directory: String,
    updated_unix_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct SessionReference {
    agent: String,
    id: String,
    working_directory: String,
    /// Per-action mode override (`terminal`, `ide` or `desktop`). Older
    /// action arguments omit it and use the agent-level `*_mode`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct LaunchPlan {
    program: String,
    args: Vec<String>,
    terminal: bool,
    status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PluginSettings {
    codex_mode: String,
    claude_mode: String,
    opencode_mode: String,
    codex_program: String,
    claude_program: String,
    opencode_program: String,
    codex_desktop_program: String,
    claude_desktop_program: String,
    opencode_desktop_program: String,
    ide_program: String,
}

impl PluginSettings {
    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let value = |key: &str, default: &str| {
            lookup(key)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        Self {
            codex_mode: value("codex_mode", "terminal"),
            claude_mode: value("claude_mode", "terminal"),
            opencode_mode: value("opencode_mode", "terminal"),
            codex_program: value("codex_program", "codex"),
            claude_program: value("claude_program", "claude"),
            opencode_program: value("opencode_program", "opencode"),
            codex_desktop_program: value("codex_desktop_program", "codex"),
            claude_desktop_program: value("claude_desktop_program", "claude"),
            opencode_desktop_program: value("opencode_desktop_program", "opencode-desktop"),
            ide_program: value("ide_program", "auto"),
        }
    }

    fn from_host() -> Self {
        Self::from_lookup(|key| host::get_setting(key).ok().flatten())
    }

    fn mode(&self, agent: Agent) -> &str {
        match agent {
            Agent::Codex => &self.codex_mode,
            Agent::Claude => &self.claude_mode,
            Agent::OpenCode => &self.opencode_mode,
        }
    }

    fn cli_program(&self, agent: Agent) -> &str {
        match agent {
            Agent::Codex => &self.codex_program,
            Agent::Claude => &self.claude_program,
            Agent::OpenCode => &self.opencode_program,
        }
    }

    fn desktop_program(&self, agent: Agent) -> &str {
        match agent {
            Agent::Codex => &self.codex_desktop_program,
            Agent::Claude => &self.claude_desktop_program,
            Agent::OpenCode => &self.opencode_desktop_program,
        }
    }

    fn ide_program(&self) -> &str {
        &self.ide_program
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Terminal,
    Ide,
    Desktop,
}

fn parse_mode(value: &str) -> Mode {
    parse_mode_override(value).unwrap_or(Mode::Terminal)
}

/// Strict parser for a per-action `SessionReference.mode`. Only `terminal`,
/// `ide` and `desktop` (case-insensitive) are accepted; any other value means
/// "no override" and keeps the agent-level `*_mode`.
fn parse_mode_override(value: &str) -> Option<Mode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "terminal" => Some(Mode::Terminal),
        "ide" => Some(Mode::Ide),
        "desktop" => Some(Mode::Desktop),
        _ => None,
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Terminal => "terminal",
        Mode::Ide => "ide",
        Mode::Desktop => "desktop",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LaunchTarget {
    Terminal {
        cli_label: String,
        terminal_label: String,
    },
    Ide {
        program: String,
        label: String,
    },
    Desktop {
        program: String,
        label: String,
    },
}

impl LaunchTarget {
    fn hint(&self) -> String {
        match self {
            Self::Terminal { .. } => "终端".to_owned(),
            Self::Ide { label, .. } => format!("IDE · {label}"),
            Self::Desktop { label, .. } => format!("桌面端 · {label}"),
        }
    }

    fn description(&self) -> String {
        match self {
            Self::Terminal {
                cli_label,
                terminal_label,
            } => format!("终端（{terminal_label}）运行 {cli_label}"),
            Self::Ide { label, .. } => format!("IDE（{label}）"),
            Self::Desktop { label, .. } => format!("桌面端（{label}）"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TargetResolution {
    Available {
        target: LaunchTarget,
        fallback: Option<String>,
    },
    Unavailable {
        message: String,
    },
}

impl TargetResolution {
    fn hint(&self) -> String {
        match self {
            Self::Available {
                target,
                fallback: Some(_),
            } => format!("{}（回退）", target.hint()),
            Self::Available {
                target,
                fallback: None,
            } => target.hint(),
            Self::Unavailable { .. } => "未检测到打开目标".to_owned(),
        }
    }

    fn detail_value(&self) -> String {
        match self {
            Self::Available { target, .. } => target.description(),
            Self::Unavailable { .. } => "未检测到可用目标".to_owned(),
        }
    }

    fn note(&self) -> Option<String> {
        match self {
            Self::Available {
                fallback: Some(note),
                ..
            } => Some(note.clone()),
            Self::Unavailable { message } => Some(message.clone()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AgentLaunchState {
    resolution: TargetResolution,
    preferred_mode: String,
    cli_program: String,
    cli_detected: bool,
}

impl AgentLaunchState {
    fn resolve(
        agent: Agent,
        settings: &PluginSettings,
        detection: &Detection,
        platform: Platform,
        probe: &dyn SystemProbe,
    ) -> Self {
        let preferred_mode = parse_mode(settings.mode(agent));
        let mut state =
            Self::resolve_for_mode(agent, preferred_mode, settings, detection, platform, probe);
        state.preferred_mode = settings.mode(agent).trim().to_ascii_lowercase();
        state
    }

    fn resolve_for_mode(
        agent: Agent,
        preferred_mode: Mode,
        settings: &PluginSettings,
        detection: &Detection,
        platform: Platform,
        probe: &dyn SystemProbe,
    ) -> Self {
        let detector = ProgramDetector::new(platform, probe);
        let cli_program = settings.cli_program(agent).to_owned();
        let cli_detected = detector.resolve_cli(&cli_program).is_some();
        let desktop_program = settings.desktop_program(agent).to_owned();
        let desktop_detected = detector.resolve_desktop(&desktop_program).is_some();
        let attempt = |mode: Mode| -> Result<(LaunchTarget, Option<String>), String> {
            match mode {
                Mode::Terminal => {
                    resolve_terminal_target(agent, &cli_program, cli_detected, detection, platform)
                        .map(|target| (target, None))
                }
                Mode::Ide => resolve_ide_target(settings, detection, &detector),
                Mode::Desktop => resolve_desktop_target(&desktop_program, desktop_detected)
                    .map(|target| (target, None)),
            }
        };
        let resolution = match attempt(preferred_mode) {
            Ok((target, fallback)) => TargetResolution::Available { target, fallback },
            Err(reason) => {
                let fallback_modes: &[Mode] = match preferred_mode {
                    Mode::Terminal => &[Mode::Ide, Mode::Desktop],
                    Mode::Ide => &[Mode::Terminal, Mode::Desktop],
                    Mode::Desktop => &[Mode::Terminal, Mode::Ide],
                };
                let mut fallback = None;
                for &mode in fallback_modes {
                    if let Ok((target, _)) = attempt(mode) {
                        fallback = Some(TargetResolution::Available {
                            fallback: Some(format!("{reason}，已改用{}", target.description())),
                            target,
                        });
                        break;
                    }
                }
                fallback.unwrap_or_else(|| TargetResolution::Unavailable {
                    message: format!(
                        "{reason}；也未检测到其他可用的打开目标（已检测终端：{}；IDE：{}；桌面端：{}）。请在插件设置中检查 {} 与 ide_program，或安装对应程序",
                        detection.terminal_summary(),
                        detection.ide_summary(),
                        if desktop_detected {
                            desktop_label(&desktop_program)
                        } else {
                            "未检测到"
                        },
                        agent.mode_setting(),
                    ),
                })
            }
        };
        Self {
            resolution,
            preferred_mode: mode_name(preferred_mode).to_owned(),
            cli_program,
            cli_detected,
        }
    }
}

/// Resolves the launch state for one action argument. A recognized `mode`
/// overrides the agent-level `*_mode`; a missing or unrecognized value keeps
/// the agent default.
fn launch_state_for_reference(
    agent: Agent,
    reference: &SessionReference,
    settings: &PluginSettings,
    detection: &Detection,
    platform: Platform,
    probe: &dyn SystemProbe,
) -> AgentLaunchState {
    match reference.mode.as_deref().and_then(parse_mode_override) {
        Some(mode) => {
            AgentLaunchState::resolve_for_mode(agent, mode, settings, detection, platform, probe)
        }
        None => AgentLaunchState::resolve(agent, settings, detection, platform, probe),
    }
}

#[derive(Clone, Debug)]
struct QueryProfile {
    settings: PluginSettings,
    detection: Detection,
    launches: [AgentLaunchState; 3],
}

impl QueryProfile {
    fn build(settings: PluginSettings, platform: Platform, probe: &dyn SystemProbe) -> Self {
        let detection = Detection::detect(platform, probe);
        let launches = Agent::ALL
            .map(|agent| AgentLaunchState::resolve(agent, &settings, &detection, platform, probe));
        Self {
            settings,
            detection,
            launches,
        }
    }

    fn state(&self, agent: Agent) -> &AgentLaunchState {
        &self.launches[agent.index()]
    }
}

fn resolve_terminal_target(
    agent: Agent,
    cli_program: &str,
    cli_detected: bool,
    detection: &Detection,
    platform: Platform,
) -> Result<LaunchTarget, String> {
    let mut missing = Vec::new();
    if detection.terminals.is_empty() {
        missing.push(match platform {
            Platform::Windows => {
                "未检测到可用终端（Windows Terminal / PowerShell / 命令提示符）".to_owned()
            }
            Platform::MacOs => {
                "未检测到可用终端（iTerm.app / Ghostty.app / WezTerm.app / Terminal.app）"
                    .to_owned()
            }
        });
    }
    if !cli_detected {
        missing.push(format!("未检测到 {} CLI（{cli_program}）", agent.label()));
    }
    if !missing.is_empty() {
        return Err(missing.join("，"));
    }
    Ok(LaunchTarget::Terminal {
        cli_label: program_label(cli_program).to_owned(),
        terminal_label: detection
            .terminal_label()
            .unwrap_or_else(|| "终端".to_owned()),
    })
}

fn resolve_ide_target(
    settings: &PluginSettings,
    detection: &Detection,
    detector: &ProgramDetector<'_>,
) -> Result<(LaunchTarget, Option<String>), String> {
    let configured = settings.ide_program().trim();
    if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
        return detection
            .ides
            .first()
            .map(|ide| {
                (
                    LaunchTarget::Ide {
                        program: ide.program.clone(),
                        label: ide.label(),
                    },
                    None,
                )
            })
            .ok_or_else(|| "未检测到 IDE（VS Code / Cursor）".to_owned());
    }
    if detector.resolve_program(configured, false).is_some() {
        return Ok((
            LaunchTarget::Ide {
                program: configured.to_owned(),
                label: ide_label(configured).to_owned(),
            },
            None,
        ));
    }
    if let Some(ide) = detection
        .ides
        .iter()
        .find(|ide| !ide.program.eq_ignore_ascii_case(configured))
    {
        let label = ide.label();
        return Ok((
            LaunchTarget::Ide {
                program: ide.program.clone(),
                label: label.clone(),
            },
            Some(format!(
                "未检测到配置的 IDE（{configured}），已改用 IDE（{label}）"
            )),
        ));
    }
    Err(format!(
        "未检测到配置的 IDE（{configured}），也未检测到 VS Code 或 Cursor"
    ))
}

fn resolve_desktop_target(program: &str, detected: bool) -> Result<LaunchTarget, String> {
    if detected {
        Ok(LaunchTarget::Desktop {
            program: program.to_owned(),
            label: desktop_label(program).to_owned(),
        })
    } else {
        Err(format!("未检测到桌面端程序（{program}）"))
    }
}

fn ide_label(program: &str) -> &str {
    match program.to_ascii_lowercase().as_str() {
        "code" => "VS Code",
        "code-insiders" => "VS Code Insiders",
        "codium" => "VSCodium",
        "cursor" => "Cursor",
        _ => program,
    }
}

fn desktop_label(program: &str) -> &str {
    match program.to_ascii_lowercase().as_str() {
        "codex" => "Codex",
        "claude" => "Claude",
        "opencode" | "opencode-desktop" => "OpenCode",
        _ => program,
    }
}

/// Returns the session directory to hand to the host only when it still
/// exists locally. The host rejects a missing working directory before it
/// spawns anything, so a session recorded on another machine or in a deleted
/// folder would otherwise be impossible to resume.
fn launch_working_directory(
    reference: &SessionReference,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<&str> {
    let trimmed = reference.working_directory.trim();
    (!trimmed.is_empty() && is_dir(Path::new(trimmed))).then_some(trimmed)
}

fn build_launch_plan(
    agent: Agent,
    reference: &SessionReference,
    state: &AgentLaunchState,
) -> Result<LaunchPlan, String> {
    let (target, fallback) = match &state.resolution {
        TargetResolution::Available { target, fallback } => (target, fallback),
        TargetResolution::Unavailable { message } => return Err(message.clone()),
    };
    let mut plan = match target {
        LaunchTarget::Terminal { terminal_label, .. } => {
            let resume_args: &[&str] = match agent {
                Agent::Codex => &["resume"],
                Agent::Claude => &["--resume"],
                Agent::OpenCode => &["--session"],
            };
            let mut args = resume_args
                .iter()
                .map(|arg| (*arg).to_owned())
                .collect::<Vec<_>>();
            args.push(reference.id.clone());
            LaunchPlan {
                program: state.cli_program.clone(),
                args,
                terminal: true,
                status: format!("已在终端（{terminal_label}）恢复 {} 会话", agent.label()),
            }
        }
        LaunchTarget::Ide { program, label } => {
            let mut args = Vec::new();
            if !reference.working_directory.trim().is_empty() {
                let lower = program.to_ascii_lowercase();
                if lower.starts_with("code") || lower.starts_with("cursor") {
                    args.push("--reuse-window".to_owned());
                }
                args.push(reference.working_directory.clone());
            }
            LaunchPlan {
                program: program.clone(),
                args,
                terminal: false,
                status: format!("已在 IDE（{label}）打开项目；IDE 模式不保证定位到具体会话"),
            }
        }
        LaunchTarget::Desktop { program, label } => LaunchPlan {
            program: program.clone(),
            args: Vec::new(),
            terminal: false,
            status: format!(
                "已启动桌面端（{label}）；桌面端没有稳定的会话定位协议，因此不会锚定会话"
            ),
        },
    };
    if let Some(note) = fallback {
        plan.status = format!(
            "{}；{}",
            truncate_utf8(note, RESUME_STATUS_FALLBACK_MAX_BYTES),
            plan.status
        );
    }
    Ok(plan)
}

#[derive(Default)]
struct AgentSessionsPlugin {
    codex: AgentCache,
    claude: AgentCache,
    opencode: AgentCache,
    profile: Option<CachedProfile>,
}

struct CachedProfile {
    profile: QueryProfile,
    loaded_at: Instant,
}

#[derive(Default)]
struct AgentCache {
    sessions: Vec<Session>,
    loaded_at: Option<Instant>,
}

fn cache_is_stale(loaded_at: Option<Instant>, now: Instant, ttl: Duration) -> bool {
    loaded_at.is_none_or(|loaded_at| now.saturating_duration_since(loaded_at) >= ttl)
}

impl AgentSessionsPlugin {
    fn cache_mut(&mut self, agent: Agent) -> &mut AgentCache {
        match agent {
            Agent::Codex => &mut self.codex,
            Agent::Claude => &mut self.claude,
            Agent::OpenCode => &mut self.opencode,
        }
    }

    fn profile(&mut self, refresh: bool) -> &QueryProfile {
        let stale = self.profile.as_ref().is_none_or(|cached| {
            cache_is_stale(Some(cached.loaded_at), Instant::now(), PROFILE_TTL)
        });
        if refresh || stale {
            let settings = PluginSettings::from_host();
            let profile = QueryProfile::build(settings, Platform::current(), &RealProbe);
            self.profile = Some(CachedProfile {
                profile,
                loaded_at: Instant::now(),
            });
        }
        &self
            .profile
            .as_ref()
            .expect("launch profile is initialized")
            .profile
    }

    fn sessions(&mut self, filter: Option<Agent>) -> Vec<Session> {
        let agents: &[Agent] = match filter {
            Some(Agent::Codex) => &[Agent::Codex],
            Some(Agent::Claude) => &[Agent::Claude],
            Some(Agent::OpenCode) => &[Agent::OpenCode],
            None => &[Agent::Codex, Agent::Claude, Agent::OpenCode],
        };
        let mut sessions = Vec::new();
        for &agent in agents {
            let cache = self.cache_mut(agent);
            let stale = cache_is_stale(cache.loaded_at, Instant::now(), SCAN_TTL);
            if stale {
                cache.sessions = scan_agent(agent);
                cache.loaded_at = Some(Instant::now());
            }
            sessions.extend(cache.sessions.iter().cloned());
        }
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_unix_ms));
        sessions
    }
}

impl PipitPlugin for AgentSessionsPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let agent_filter = Agent::from_id(req.scope_id.as_str());
        let sessions = self.sessions(agent_filter);
        let profile = self.profile(false);
        query_items_for_sessions(sessions, &req.query, req.limit, profile)
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let mut reference: SessionReference = match serde_json::from_str(&req.argument) {
            Ok(reference) => reference,
            Err(error) => {
                return ActionResponse {
                    status: format!("会话参数无效：{error}"),
                    ..ActionResponse::default()
                };
            }
        };
        let Some(agent) = Agent::from_id(&reference.agent) else {
            return ActionResponse {
                status: "未知的 Agent 类型".to_owned(),
                ..ActionResponse::default()
            };
        };
        let working_directory_missing = !reference.working_directory.trim().is_empty()
            && launch_working_directory(&reference, |path| path.is_dir()).is_none();
        if working_directory_missing {
            reference.working_directory.clear();
        }
        let profile = self.profile(true);
        let state = launch_state_for_reference(
            agent,
            &reference,
            &profile.settings,
            &profile.detection,
            Platform::current(),
            &RealProbe,
        );
        let plan = match build_launch_plan(agent, &reference, &state) {
            Ok(plan) => plan,
            Err(message) => {
                return ActionResponse {
                    status: message,
                    ..ActionResponse::default()
                };
            }
        };
        let working_directory = launch_working_directory(&reference, |path| path.is_dir());
        if let Err(error) =
            host::spawn_process(&plan.program, &plan.args, working_directory, plan.terminal)
        {
            return ActionResponse {
                status: format!(
                    "启动失败：{} 无法启动（{error}）；当前检测到终端：{}，IDE：{}。请在插件设置中检查打开方式和程序名",
                    plan.program,
                    profile.detection.terminal_summary(),
                    profile.detection.ide_summary(),
                ),
                ..ActionResponse::default()
            };
        }
        let mut status = plan.status;
        if working_directory_missing {
            status.push_str("；会话记录的项目目录不存在，已忽略");
        }
        ActionResponse {
            status,
            ..ActionResponse::default()
        }
    }
}

fn query_items_for_sessions(
    sessions: Vec<Session>,
    query: &str,
    limit: u16,
    profile: &QueryProfile,
) -> Vec<QueryItem> {
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let limit = usize::from(limit.clamp(1, 50));
    let mut ranked: Vec<_> = sessions
        .into_iter()
        .filter_map(|session| {
            let score = session_search_score(&session, &tokens)?;
            Some((score, session))
        })
        .collect();
    ranked.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| right.updated_unix_ms.cmp(&left.updated_unix_ms))
    });
    ranked
        .into_iter()
        .take(limit)
        .enumerate()
        .filter_map(|(index, (_, session))| {
            query_item(&session, profile, index < MAX_DETAIL_ITEMS_PER_QUERY)
        })
        .collect()
}

fn query_item(
    session: &Session,
    profile: &QueryProfile,
    include_detail: bool,
) -> Option<QueryItem> {
    let reference = SessionReference {
        agent: session.agent.id().to_owned(),
        id: session.id.clone(),
        working_directory: session.working_directory.clone(),
        mode: None,
    };
    let action_argument = serde_json::to_string(&reference).ok()?;
    if action_argument.len() > MAX_ACTION_ARGUMENT_BYTES {
        return None;
    }
    let secondary_actions = secondary_actions_for(session, profile);
    let project = session_project(session);
    let state = profile.state(session.agent);
    let detail = include_detail
        .then(|| build_session_detail(session, project, profile, state, &secondary_actions));
    Some(QueryItem {
        id: truncate_utf8(
            &format!("{}:{}", session.agent.id(), session.id),
            MAX_QUERY_ID_BYTES,
        ),
        title: session.title.clone(),
        subtitle: truncate_utf8(
            &format!(
                "{} · {} · {} · {}",
                session.agent.label(),
                state.resolution.hint(),
                project,
                short_session_id(&session.id)
            ),
            MAX_SUBTITLE_BYTES,
        ),
        icon_kind: "code".to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: "open".to_owned(),
        action_argument,
        secondary_actions,
        detail,
    })
}

fn mode_action_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Terminal => "在终端中恢复会话",
        Mode::Ide => "在 IDE 中打开项目",
        Mode::Desktop => "启动桌面端",
    }
}

fn mode_action_spec(session: &Session, mode: Mode) -> Option<DynamicActionSpec> {
    let reference = SessionReference {
        agent: session.agent.id().to_owned(),
        id: session.id.clone(),
        working_directory: session.working_directory.clone(),
        mode: Some(mode_name(mode).to_owned()),
    };
    let action_argument = serde_json::to_string(&reference).ok()?;
    if action_argument.len() > MAX_ACTION_ARGUMENT_BYTES {
        return None;
    }
    Some(DynamicActionSpec {
        label: mode_action_label(mode).to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: "open".to_owned(),
        action_argument,
    })
}

/// Every result offers the two modes other than the agent's configured
/// default; the primary action keeps using the default.
fn secondary_actions_for(session: &Session, profile: &QueryProfile) -> Vec<DynamicActionSpec> {
    let default_mode = parse_mode(profile.settings.mode(session.agent));
    [Mode::Terminal, Mode::Ide, Mode::Desktop]
        .into_iter()
        .filter(|mode| *mode != default_mode)
        .filter_map(|mode| mode_action_spec(session, mode))
        .collect()
}

fn session_project(session: &Session) -> &str {
    session
        .working_directory
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("未记录项目目录")
}

fn build_session_detail(
    session: &Session,
    project: &str,
    profile: &QueryProfile,
    state: &AgentLaunchState,
    secondary_actions: &[DynamicActionSpec],
) -> DynamicDetail {
    let mut blocks = vec![
        DetailBlock::KeyValue {
            key: "打开方式".to_owned(),
            value: truncate_utf8(&state.resolution.detail_value(), MAX_DETAIL_VALUE_BYTES),
            copyable: false,
        },
        DetailBlock::KeyValue {
            key: "当前终端".to_owned(),
            value: truncate_utf8(
                &profile.detection.current_terminal_summary(),
                MAX_DETAIL_VALUE_BYTES,
            ),
            copyable: false,
        },
        DetailBlock::KeyValue {
            key: "已检测终端".to_owned(),
            value: truncate_utf8(
                &profile.detection.terminal_summary(),
                MAX_DETAIL_VALUE_BYTES,
            ),
            copyable: false,
        },
        DetailBlock::KeyValue {
            key: "已检测 IDE".to_owned(),
            value: truncate_utf8(&profile.detection.ide_summary(), MAX_DETAIL_VALUE_BYTES),
            copyable: false,
        },
        DetailBlock::KeyValue {
            key: "Agent CLI".to_owned(),
            value: format!(
                "{}：{}",
                state.cli_program,
                if state.cli_detected {
                    "已安装"
                } else {
                    "未检测到"
                }
            ),
            copyable: false,
        },
        DetailBlock::KeyValue {
            key: "配置".to_owned(),
            value: truncate_utf8(
                &format!(
                    "{}={}，ide_program={}",
                    session.agent.mode_setting(),
                    state.preferred_mode,
                    profile.settings.ide_program()
                ),
                MAX_DETAIL_VALUE_BYTES,
            ),
            copyable: false,
        },
    ];
    if let Some(note) = state.resolution.note() {
        let tone = match state.resolution {
            TargetResolution::Unavailable { .. } => NoticeTone::Error,
            _ => NoticeTone::Warning,
        };
        blocks.push(DetailBlock::Notice {
            tone,
            text: truncate_utf8(&note, MAX_DETAIL_NOTICE_BYTES),
        });
    }
    let mut detail = DynamicDetail {
        title: truncate_utf8(&session.title, MAX_DETAIL_TITLE_BYTES),
        subtitle: truncate_utf8(
            &format!("{} · {}", session.agent.label(), project),
            MAX_DETAIL_SUBTITLE_BYTES,
        ),
        blocks,
        actions: secondary_actions
            .iter()
            .map(|spec| DynamicDetailAction {
                spec: spec.clone(),
                primary: false,
            })
            .collect(),
    };
    if detail.encoded_bytes() > MAX_DETAIL_BYTES {
        detail.actions.clear();
    }
    detail
}

#[cfg(test)]
fn session_matches(session: &Session, query: &str) -> bool {
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    session_search_score(session, &tokens).is_some()
}

fn session_search_score(session: &Session, tokens: &[String]) -> Option<u64> {
    let title = session.title.to_lowercase();
    let mut score = 0u64;
    for token in tokens {
        let field_score = if title == *token {
            160
        } else if title.starts_with(token) {
            110
        } else if title.contains(token) {
            80
        } else {
            return None;
        };
        score = score.saturating_add(field_score);
    }
    if !tokens.is_empty() {
        let phrase = tokens.join(" ");
        if title == phrase {
            score = score.saturating_add(300);
        } else if title.contains(&phrase) {
            score = score.saturating_add(90);
        }
    }
    Some(score)
}

fn scan_agent(agent: Agent) -> Vec<Session> {
    match agent {
        Agent::Codex => scan_codex(),
        Agent::Claude => scan_claude(),
        Agent::OpenCode => scan_opencode(),
    }
}

fn scan_codex() -> Vec<Session> {
    let Ok(entries) = host::list_files("~/.codex/sessions", 6, 1000) else {
        return Vec::new();
    };
    let thread_names = load_codex_thread_names();
    let mut files: Vec<_> = entries
        .into_iter()
        .filter(|entry| !entry.is_directory && extension_eq(&entry.path, "jsonl"))
        .collect();
    files.sort_by_key(|entry| std::cmp::Reverse(entry.modified_unix_ms));
    files.truncate(MAX_SCAN_FILES_PER_AGENT);
    files
        .into_iter()
        .filter_map(|entry| {
            let bytes = host::read_file(&entry.path, 0, MAX_SESSION_PREFIX_BYTES).ok()?;
            let mut session = parse_codex_session(&bytes, &entry.path, entry.modified_unix_ms)?;
            if let Some(title) = thread_names
                .get(&session.id)
                .and_then(|title| normalize_title(title))
            {
                session.title = title;
            }
            Some(session)
        })
        .collect()
}

fn load_codex_thread_names() -> HashMap<String, String> {
    host::read_file("~/.codex/session_index.jsonl", 0, MAX_SESSION_INDEX_BYTES)
        .map(|bytes| parse_codex_thread_names(&bytes))
        .unwrap_or_default()
}

fn parse_codex_thread_names(bytes: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut names = HashMap::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(id) = record["id"].as_str().filter(|value| !value.is_empty()) else {
            continue;
        };
        let Some(title) = record["thread_name"].as_str().and_then(normalize_title) else {
            continue;
        };
        names.insert(id.to_owned(), title);
    }
    names
}

fn scan_claude() -> Vec<Session> {
    let Ok(entries) = host::list_files("~/.claude/projects", 5, 1000) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .into_iter()
        .filter(|entry| !entry.is_directory && extension_eq(&entry.path, "jsonl"))
        .collect();
    files.sort_by_key(|entry| std::cmp::Reverse(entry.modified_unix_ms));
    files.truncate(MAX_SCAN_FILES_PER_AGENT);
    files
        .into_iter()
        .filter_map(|entry| {
            let bytes = host::read_file(&entry.path, 0, MAX_SESSION_PREFIX_BYTES).ok()?;
            parse_claude_session(&bytes, &entry.path, entry.modified_unix_ms)
        })
        .collect()
}

fn scan_opencode() -> Vec<Session> {
    let legacy = scan_opencode_legacy_json();
    let database = load_opencode_database_from_host();
    merge_opencode_sessions(legacy, database)
}

fn scan_opencode_legacy_json() -> Vec<Session> {
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for directory in OPENCODE_LEGACY_SESSION_DIRS {
        let Ok(entries) = host::list_files(directory, 5, 1000) else {
            continue;
        };
        for entry in entries {
            if !entry.is_directory
                && extension_eq(&entry.path, "json")
                && seen.insert(entry.path.clone())
            {
                files.push(entry);
            }
        }
    }
    files.sort_by_key(|entry| std::cmp::Reverse(entry.modified_unix_ms));
    files
        .into_iter()
        .take(MAX_SCAN_FILES_PER_AGENT)
        .filter_map(|entry| {
            let bytes = host::read_file(&entry.path, 0, MAX_SESSION_PREFIX_BYTES).ok()?;
            parse_opencode_session(&bytes, &entry.path, entry.modified_unix_ms)
        })
        .collect()
}

fn load_opencode_database_from_host() -> Vec<Session> {
    let available = host::path_service_available();
    load_opencode_database_from_host_with(available, host::resolve_read_path)
}

fn load_opencode_database_from_host_with(
    available: bool,
    mut resolve: impl FnMut(&str) -> Result<String, String>,
) -> Vec<Session> {
    if !available {
        return Vec::new();
    }
    for candidate in OPENCODE_DB_PATHS {
        if let Ok(path) = resolve(candidate) {
            return load_opencode_database(Path::new(&path));
        }
    }
    Vec::new()
}

fn open_opencode_connection(path: &Path) -> Option<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    connection
        .busy_timeout(Duration::from_millis(OPENCODE_DB_BUSY_TIMEOUT_MS))
        .ok()?;
    connection.execute_batch("PRAGMA query_only = ON;").ok()?;
    Some(connection)
}

fn load_opencode_database(path: &Path) -> Vec<Session> {
    let Some(connection) = open_opencode_connection(path) else {
        return Vec::new();
    };
    let session_rows = query_opencode_table(&connection, "session");
    let session_v2_rows = query_opencode_table(&connection, "session_v2");
    merge_opencode_tables(session_rows, session_v2_rows)
}

fn query_opencode_table(connection: &Connection, table: &str) -> Vec<Session> {
    let sql = match table {
        "session" => {
            "SELECT id, title, directory, time_updated FROM \"session\" \
             ORDER BY time_updated DESC LIMIT 401"
        }
        "session_v2" => {
            "SELECT id, title, directory, time_updated FROM \"session_v2\" \
             ORDER BY time_updated DESC LIMIT 401"
        }
        _ => return Vec::new(),
    };
    let Ok(mut statement) = connection.prepare(sql) else {
        return Vec::new();
    };
    let mut rows = match statement.query([]) {
        Ok(rows) => rows,
        Err(_) => return Vec::new(),
    };
    let mut sessions = Vec::new();
    loop {
        match rows.next() {
            Ok(Some(row)) => {
                if let Some(session) = parse_opencode_database_row(row) {
                    sessions.push(session);
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    sessions
}

fn parse_opencode_database_row(row: &rusqlite::Row<'_>) -> Option<Session> {
    let id = match row.get_ref(0).ok()? {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?,
        _ => return None,
    };
    if id.trim().is_empty() {
        return None;
    }
    let title = database_text_column(row, 1)?;
    let working_directory = database_text_column(row, 2)?;
    let updated_unix_ms = match row.get_ref(3).ok()? {
        ValueRef::Integer(value) if value >= 0 => u64::try_from(value).ok()?,
        _ => return None,
    };
    Some(build_session(
        Agent::OpenCode,
        id.to_owned(),
        title,
        working_directory,
        updated_unix_ms,
    ))
}

fn database_text_column(row: &rusqlite::Row<'_>, index: usize) -> Option<String> {
    match row.get_ref(index).ok()? {
        ValueRef::Text(bytes) => Some(std::str::from_utf8(bytes).ok()?.to_owned()),
        ValueRef::Null => Some(String::new()),
        _ => None,
    }
}

fn merge_opencode_tables(
    session_rows: Vec<Session>,
    session_v2_rows: Vec<Session>,
) -> Vec<Session> {
    let mut merged: HashMap<String, Session> = HashMap::new();
    for session in session_rows {
        match merged.get(&session.id) {
            Some(existing) if session.updated_unix_ms <= existing.updated_unix_ms => {}
            _ => {
                merged.insert(session.id.clone(), session);
            }
        }
    }
    for session in session_v2_rows {
        match merged.get(&session.id) {
            Some(existing) if session.updated_unix_ms < existing.updated_unix_ms => {}
            _ => {
                merged.insert(session.id.clone(), session);
            }
        }
    }
    let mut sessions: Vec<_> = merged.into_values().collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_unix_ms));
    sessions
}

fn merge_opencode_sessions(legacy: Vec<Session>, database: Vec<Session>) -> Vec<Session> {
    let mut merged: HashMap<String, Session> = HashMap::new();
    for session in legacy {
        match merged.get(&session.id) {
            Some(existing) if session.updated_unix_ms <= existing.updated_unix_ms => {}
            _ => {
                merged.insert(session.id.clone(), session);
            }
        }
    }
    for session in database {
        match merged.get(&session.id) {
            Some(existing) if session.updated_unix_ms <= existing.updated_unix_ms => {}
            _ => {
                merged.insert(session.id.clone(), session);
            }
        }
    }
    let mut sessions: Vec<_> = merged.into_values().collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_unix_ms));
    sessions.truncate(MAX_OPENCODE_SESSIONS);
    sessions
}

fn parse_codex_session(bytes: &[u8], path: &str, modified: u64) -> Option<Session> {
    let text = String::from_utf8_lossy(bytes);
    let mut id: Option<String> = None;
    let mut working_directory = String::new();
    let mut title = String::new();
    let mut saw_record = false;
    // Tolerate a BOM, a blank leading line or a partially written header: the
    // first line is not guaranteed to be `session_meta`, and a session must
    // stay searchable as long as one of its records parses.
    for line in text.lines().take(180) {
        let line = line.trim_start_matches('\u{feff}').trim();
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        saw_record = true;
        let record_payload = &record["payload"];
        if record["type"] == "session_meta" {
            if id.is_none()
                && let Some(value) = record_payload["id"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .or_else(|| record["session_id"].as_str())
            {
                id = Some(value.to_owned());
            }
            if working_directory.is_empty()
                && let Some(value) = record_payload["cwd"]
                    .as_str()
                    .or_else(|| record["cwd"].as_str())
            {
                working_directory = value.to_owned();
            }
        } else {
            if id.is_none()
                && let Some(value) = record["session_id"]
                    .as_str()
                    .filter(|value| !value.is_empty())
            {
                id = Some(value.to_owned());
            }
            if working_directory.is_empty()
                && let Some(value) = record["cwd"].as_str()
            {
                working_directory = value.to_owned();
            }
        }
        if title.is_empty() {
            if record["type"] == "response_item"
                && record_payload["type"] == "message"
                && record_payload["role"] == "user"
                && let Some(text) = message_content_text(record_payload)
            {
                title = text;
            } else if record["type"] == "event_msg"
                && record_payload["type"] == "user_message"
                && let Some(text) = record_payload["message"].as_str()
            {
                title = text.to_owned();
            }
        }
    }
    if !saw_record {
        return None;
    }
    let id = id.unwrap_or_else(|| file_stem(path));
    Some(build_session(
        Agent::Codex,
        id,
        title,
        working_directory,
        modified,
    ))
}

fn parse_claude_session(bytes: &[u8], path: &str, modified: u64) -> Option<Session> {
    let text = String::from_utf8_lossy(bytes);
    let mut id = file_stem(path);
    let mut working_directory = String::new();
    let mut custom_title = String::new();
    let mut summary_title = String::new();
    let mut fallback_title = String::new();
    let mut saw_record = false;
    for line in text.lines().take(180) {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        saw_record = true;
        if let Some(value) = record["sessionId"].as_str() {
            id = value.to_owned();
        }
        if working_directory.is_empty()
            && let Some(value) = record["cwd"].as_str()
        {
            working_directory = value.to_owned();
        }
        if custom_title.is_empty()
            && let Some(title) = record["customTitle"]
                .as_str()
                .or_else(|| record["custom_title"].as_str())
                .and_then(normalize_title)
        {
            custom_title = title;
        }
        if summary_title.is_empty()
            && let Some(title) = record["summary"].as_str().and_then(normalize_title)
        {
            summary_title = title;
        }
        if fallback_title.is_empty()
            && record["message"]["role"] == "user"
            && let Some(title) = message_content_text(&record["message"])
        {
            fallback_title = title;
        }
    }
    let title = if !custom_title.is_empty() {
        custom_title
    } else if !summary_title.is_empty() {
        summary_title
    } else {
        fallback_title
    };
    saw_record.then(|| build_session(Agent::Claude, id, title, working_directory, modified))
}

fn parse_opencode_session(bytes: &[u8], path: &str, modified: u64) -> Option<Session> {
    let record: Value = serde_json::from_slice(bytes).ok()?;
    let id = record["id"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| file_stem(path));
    let updated = record["time"]["updated"]
        .as_u64()
        .or_else(|| record["updated"].as_u64())
        .unwrap_or(modified);
    Some(build_session(
        Agent::OpenCode,
        id,
        record["title"].as_str().unwrap_or("").to_owned(),
        record["directory"].as_str().unwrap_or("").to_owned(),
        updated,
    ))
}

fn build_session(
    agent: Agent,
    id: String,
    title: String,
    working_directory: String,
    updated_unix_ms: u64,
) -> Session {
    let title = normalize_title(&title).unwrap_or_else(|| "未命名会话".to_owned());
    Session {
        agent,
        id,
        title,
        working_directory,
        updated_unix_ms,
    }
}

fn message_content_text(message: &Value) -> Option<String> {
    let content = &message["content"];
    if let Some(text) = content.as_str() {
        return normalize_title(text);
    }
    content.as_array()?.iter().find_map(|part| {
        let text = part["text"].as_str().or_else(|| part["content"].as_str())?;
        normalize_title(text)
    })
}

fn normalize_title(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty()
        || collapsed.starts_with("<environment_context>")
        || collapsed.starts_with("<turn_aborted>")
        || collapsed.starts_with("# AGENTS.md")
        || collapsed.starts_with("<INSTRUCTIONS>")
    {
        None
    } else {
        Some(truncate_text(&collapsed, MAX_TITLE_CHARS, MAX_TITLE_BYTES))
    }
}

fn truncate_text(value: &str, max_chars: usize, max_bytes: usize) -> String {
    let mut output = String::new();
    for character in value.chars().take(max_chars) {
        if output.len() + character.len_utf8() > max_bytes {
            break;
        }
        output.push(character);
    }
    output
}

fn truncate_utf8(value: &str, max_bytes: usize) -> String {
    truncate_text(value, usize::MAX, max_bytes)
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("session")
        .to_owned()
}

fn extension_eq(path: &str, expected: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(expected))
}

fn short_session_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<AgentSessionsPlugin>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// Deterministic in-memory probe so Windows and macOS detection rules can
    /// be exercised on any build host.
    #[derive(Clone)]
    struct FakeProbe {
        platform: Platform,
        env: HashMap<String, String>,
        files: HashSet<String>,
        dirs: HashSet<String>,
    }

    impl FakeProbe {
        fn new(platform: Platform) -> Self {
            Self {
                platform,
                env: HashMap::new(),
                files: HashSet::new(),
                dirs: HashSet::new(),
            }
        }

        fn with_env(mut self, key: &str, value: &str) -> Self {
            self.env.insert(key.to_owned(), value.to_owned());
            self
        }

        fn with_file(mut self, path: &str) -> Self {
            self.files.insert(self.normalize(Path::new(path)));
            self
        }

        fn with_dir(mut self, path: &str) -> Self {
            self.dirs.insert(self.normalize(Path::new(path)));
            self
        }

        fn with_app_bundle(mut self, path: &str) -> Self {
            self = self.with_dir(path);
            self.with_file(&format!("{path}/Contents/Info.plist"))
        }

        fn normalize(&self, path: &Path) -> String {
            let text = path.to_string_lossy().replace('\\', "/");
            if self.platform == Platform::Windows {
                text.to_ascii_lowercase()
            } else {
                text
            }
        }
    }

    impl SystemProbe for FakeProbe {
        fn env(&self, key: &str) -> Option<String> {
            self.env
                .get(key)
                .or_else(|| self.env.get(&key.to_ascii_uppercase()))
                .cloned()
        }

        fn is_file(&self, path: &Path) -> bool {
            self.files.contains(&self.normalize(path))
        }

        fn is_dir(&self, path: &Path) -> bool {
            self.dirs.contains(&self.normalize(path))
        }
    }

    fn settings_with(pairs: &[(&str, &str)]) -> PluginSettings {
        PluginSettings::from_lookup(|key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    fn profile_with(platform: Platform, probe: &FakeProbe, pairs: &[(&str, &str)]) -> QueryProfile {
        QueryProfile::build(settings_with(pairs), platform, probe)
    }

    /// Windows probe with Windows Terminal, VS Code and npm-installed CLIs.
    fn windows_workstation() -> FakeProbe {
        FakeProbe::new(Platform::Windows)
            .with_env("LOCALAPPDATA", r"C:\Users\Me\AppData\Local")
            .with_env("APPDATA", r"C:\Users\Me\AppData\Roaming")
            .with_env("USERPROFILE", r"C:\Users\Me")
            .with_env("SYSTEMROOT", r"C:\Windows")
            .with_file(r"C:\Users\Me\AppData\Local\Microsoft\WindowsApps\wt.exe")
            .with_file(r"C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe")
            .with_file(r"C:\Windows\System32\cmd.exe")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\codex.cmd")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\claude.cmd")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\opencode.cmd")
    }

    fn sample_session(agent: Agent, id: &str, updated_unix_ms: u64) -> Session {
        Session {
            agent,
            id: id.to_owned(),
            title: format!("Needle session {id}"),
            working_directory: r"D:\work\demo".to_owned(),
            updated_unix_ms,
        }
    }

    #[test]
    fn windows_detection_finds_installed_terminals_and_ides() {
        let probe = windows_workstation()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\cursor\Cursor.exe");
        let detection = Detection::detect(Platform::Windows, &probe);
        let terminals: Vec<_> = detection
            .terminals
            .iter()
            .map(|program| program.program.as_str())
            .collect();
        assert_eq!(terminals, ["wt", "cmd"]);
        let ides: Vec<_> = detection
            .ides
            .iter()
            .map(|program| program.program.as_str())
            .collect();
        assert_eq!(ides, ["code", "cursor"]);
        assert_eq!(
            detection.terminal_label().as_deref(),
            Some("Windows Terminal")
        );
        assert_eq!(detection.terminal_summary(), "Windows Terminal、命令提示符");
        assert_eq!(detection.ide_summary(), "VS Code、Cursor");

        let detector = ProgramDetector::new(Platform::Windows, &probe);
        assert!(detector.resolve_cli("codex").is_some());
        assert!(detector.resolve_cli("pwsh").is_none());
        assert!(detector.resolve_cli("..\\codex").is_none());
    }

    #[test]
    fn windows_detection_follows_path_and_pathext() {
        let probe = FakeProbe::new(Platform::Windows)
            .with_env("PATH", r#""D:\tools";E:\bin"#)
            .with_env("PATHEXT", ".EXE;.CMD")
            .with_file(r"D:\tools\custom-agent.exe");
        let detector = ProgramDetector::new(Platform::Windows, &probe);
        assert_eq!(
            detector.resolve_cli("custom-agent"),
            Some(std::path::Path::new(r"D:\tools").join("custom-agent.exe"))
        );
        assert!(detector.resolve_cli("missing").is_none());
    }

    #[test]
    fn macos_detection_uses_terminal_app_fallback_dirs_and_app_bundles() {
        let probe = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_env("PATH", "/usr/bin:/opt/homebrew/bin")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app")
            .with_app_bundle("/Applications/Visual Studio Code.app")
            .with_app_bundle("/Users/me/Applications/Cursor.app")
            .with_file("/Users/me/.claude/local/claude");
        let detection = Detection::detect(Platform::MacOs, &probe);
        assert_eq!(detection.terminal_summary(), "Terminal.app");
        assert_eq!(detection.ide_summary(), "VS Code、Cursor");
        let detector = ProgramDetector::new(Platform::MacOs, &probe);
        assert_eq!(
            detector.resolve_cli("claude"),
            Some(std::path::PathBuf::from("/Users/me/.claude/local/claude"))
        );
        // Terminal launches accept CLIs only, never `.app` bundles.
        assert!(detector.resolve_cli("code").is_none());
        assert_eq!(
            detector.resolve_program("code", false),
            Some(std::path::PathBuf::from(
                "/Applications/Visual Studio Code.app"
            ))
        );
    }

    #[test]
    fn macos_detection_prefers_iterm_when_installed() {
        let probe = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app")
            .with_app_bundle("/Users/me/Applications/iTerm.app");
        let detection = Detection::detect(Platform::MacOs, &probe);
        let programs: Vec<_> = detection
            .terminals
            .iter()
            .map(|terminal| terminal.program.as_str())
            .collect();
        assert_eq!(programs, ["iterm.app", "terminal.app"]);
        assert_eq!(detection.terminal_label().as_deref(), Some("iTerm.app"));
        assert_eq!(detection.terminal_summary(), "iTerm.app、Terminal.app");
    }

    #[test]
    fn parses_codex_metadata_and_first_user_message() {
        let bytes = br#"{"type":"session_meta","payload":{"id":"019-session","cwd":"D:\\work\\demo","timestamp":"2026-12-20T10:00:00Z"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix the plugin protocol"}]}}
"#;
        let session = parse_codex_session(bytes, "rollout-019.jsonl", 42).expect("session");
        assert_eq!(session.id, "019-session");
        assert_eq!(session.title, "Fix the plugin protocol");
        assert_eq!(session.working_directory, r"D:\work\demo");
        assert_eq!(session.updated_unix_ms, 42);
    }

    #[test]
    fn filters_by_agent_and_search_text() {
        let sessions = [
            Session {
                agent: Agent::Codex,
                id: "codex-1".into(),
                title: "Protocol design".into(),
                working_directory: r"D:\work\pipit".into(),
                updated_unix_ms: 2,
            },
            Session {
                agent: Agent::Claude,
                id: "claude-1".into(),
                title: "Launcher styling".into(),
                working_directory: r"D:\work\ui".into(),
                updated_unix_ms: 1,
            },
        ];
        assert!(session_matches(&sessions[0], "protocol design"));
        assert!(!session_matches(&sessions[0], "pipit"));
        assert!(!session_matches(&sessions[0], "codex protocol"));
        assert!(!session_matches(&sessions[0], "codex"));
        assert!(!session_matches(&sessions[0], "codex-1"));
        assert!(!session_matches(&sessions[0], "styling"));
        assert_eq!(Agent::from_id("claude"), Some(Agent::Claude));
    }

    #[test]
    fn multi_term_search_prefers_title_matches_over_newer_noise() {
        let sessions = vec![
            Session {
                agent: Agent::Codex,
                id: "newer".into(),
                title: "Protocol cleanup".into(),
                working_directory: r"D:\work\protocol".into(),
                updated_unix_ms: 20,
            },
            Session {
                agent: Agent::Codex,
                id: "older".into(),
                title: "Fix protocol design".into(),
                working_directory: r"D:\work\pipit".into(),
                updated_unix_ms: 10,
            },
        ];
        let tokens = vec!["protocol".to_owned(), "design".to_owned()];
        let mut ranked: Vec<_> = sessions
            .into_iter()
            .filter_map(|session| {
                let score = session_search_score(&session, &tokens)?;
                Some((score, session))
            })
            .collect();
        ranked.sort_by(|(left_score, left), (right_score, right)| {
            right_score
                .cmp(left_score)
                .then_with(|| right.updated_unix_ms.cmp(&left.updated_unix_ms))
        });
        assert_eq!(ranked[0].1.id, "older");
    }

    #[test]
    fn codex_thread_names_use_the_latest_renamed_title() {
        let bytes =
            br#"{"id":"session-a","thread_name":"Initial name","updated_at":"2026-12-20T10:00:00Z"}
{"id":"session-a","thread_name":"Renamed session","updated_at":"2026-12-21T10:00:00Z"}
{"id":"session-b","thread_name":"   ","updated_at":"2026-12-21T11:00:00Z"}
"#;
        let names = parse_codex_thread_names(bytes);
        assert_eq!(
            names.get("session-a").map(String::as_str),
            Some("Renamed session")
        );
        assert!(!names.contains_key("session-b"));
    }

    #[test]
    fn unnamed_sessions_never_use_their_id_as_the_title() {
        let session = build_session(
            Agent::Codex,
            "01a29416-f6e1-7ef2-8e91-6a0a7e7c4cc2".into(),
            String::new(),
            r"D:\work\pipit".into(),
            42,
        );
        assert_eq!(session.title, "未命名会话");
        assert!(!session_matches(&session, "01a29416"));
    }

    #[test]
    fn claude_custom_title_beats_summary_and_first_message() {
        let bytes = br#"{"sessionId":"claude-session","cwd":"D:\\work\\demo","message":{"role":"user","content":"Fallback prompt"}}
{"type":"summary","summary":"Generated summary"}
{"type":"custom-title","customTitle":"Renamed Claude session"}
"#;
        let session = parse_claude_session(bytes, "claude.jsonl", 42).expect("session");
        assert_eq!(session.title, "Renamed Claude session");
    }

    #[test]
    fn cache_ttl_expires_after_the_configured_duration() {
        let now = Instant::now();
        assert!(cache_is_stale(None, now, SCAN_TTL));
        assert!(!cache_is_stale(Some(now), now, SCAN_TTL));
        assert!(!cache_is_stale(
            Some(now),
            now + SCAN_TTL - Duration::from_millis(1),
            SCAN_TTL
        ));
        assert!(cache_is_stale(Some(now), now + SCAN_TTL, SCAN_TTL));
        assert!(!cache_is_stale(Some(now + SCAN_TTL), now, SCAN_TTL));
        assert_eq!(SCAN_TTL, Duration::from_secs(30));
        assert_eq!(SCAN_TTL, PROFILE_TTL);
    }

    #[test]
    fn codex_parser_tolerates_bom_blank_lines_and_missing_metadata() {
        let lines = [
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": "019-bom", "cwd": r"D:\work\demo"}
            })
            .to_string(),
            serde_json::json!({
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{"type": "input_text", "text": "Recovered title"}]
                }
            })
            .to_string(),
        ];
        let bytes = format!("\u{feff}\n{}\n", lines.join("\n"));
        let session = parse_codex_session(bytes.as_bytes(), "rollout-bom.jsonl", 7)
            .expect("session with BOM and blank first line");
        assert_eq!(session.id, "019-bom");
        assert_eq!(session.working_directory, r"D:\work\demo");
        assert_eq!(session.title, "Recovered title");

        let headerless = br#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"No metadata title"}]}}"#;
        let session =
            parse_codex_session(headerless, "rollout-plain.jsonl", 8).expect("headerless session");
        assert_eq!(session.id, "rollout-plain");
        assert_eq!(session.working_directory, "");
        assert_eq!(session.title, "No metadata title");

        assert!(parse_codex_session(b"not json\n", "broken.jsonl", 9).is_none());
    }

    #[test]
    fn launch_working_directory_drops_missing_or_blank_paths() {
        let mut reference = SessionReference {
            agent: "codex".into(),
            id: "session-1".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        assert_eq!(
            launch_working_directory(&reference, |path| path == Path::new(r"D:\work\demo")),
            Some(r"D:\work\demo")
        );
        assert_eq!(launch_working_directory(&reference, |_| false), None);
        reference.working_directory = "   ".into();
        assert_eq!(launch_working_directory(&reference, |_| true), None);
        reference.working_directory = r"  D:\work\demo  ".into();
        assert_eq!(
            launch_working_directory(&reference, |path| path == Path::new(r"D:\work\demo")),
            Some(r"D:\work\demo")
        );
    }

    #[test]
    fn skips_injected_context_when_selecting_session_title() {
        let bytes = br#"{"type":"session_meta","payload":{"id":"019-session","cwd":"D:\\work\\demo"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context> injected</environment_context>"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Actual user request"}]}}
"#;
        let session = parse_codex_session(bytes, "rollout-019.jsonl", 42).expect("session");
        assert_eq!(session.title, "Actual user request");
    }

    #[test]
    fn selects_first_non_injected_content_part() {
        let message = serde_json::json!({
            "content": [
                {"type": "input_text", "text": "<environment_context> ignored"},
                {"type": "input_text", "text": "Real user request"}
            ]
        });
        assert_eq!(
            message_content_text(&message).as_deref(),
            Some("Real user request")
        );
    }

    #[test]
    fn query_items_respect_rpc_utf8_byte_limits() {
        let long_title = "会话标题".repeat(40);
        let session = Session {
            agent: Agent::Codex,
            id: format!("session-{}", "x".repeat(200)),
            title: normalize_title(&long_title).expect("title"),
            working_directory: format!("D:\\{}\\project", "中文目录".repeat(60)),
            updated_unix_ms: 42,
        };
        let profile = profile_with(Platform::Windows, &windows_workstation(), &[]);
        let item = query_item(&session, &profile, true).expect("item");
        assert!(item.title.len() <= MAX_TITLE_BYTES);
        assert!(item.subtitle.len() <= MAX_SUBTITLE_BYTES);
        assert!(item.id.len() <= MAX_QUERY_ID_BYTES);
        assert!(item.action_argument.len() <= MAX_ACTION_ARGUMENT_BYTES);
        assert!(item.title.chars().count() <= MAX_TITLE_CHARS);
    }

    #[test]
    fn terminal_mode_resumes_exact_session() {
        let reference = SessionReference {
            agent: "codex".into(),
            id: "session-123".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let probe = windows_workstation();
        let profile = profile_with(Platform::Windows, &probe, &[]);
        let state = profile.state(Agent::Codex);
        let plan = build_launch_plan(Agent::Codex, &reference, state).expect("plan");
        assert_eq!(plan.program, "codex");
        assert_eq!(plan.args, vec!["resume", "session-123"]);
        assert!(plan.terminal);
        assert!(plan.status.contains("终端（Windows Terminal）"));
        assert!(plan.status.contains("Codex"));
    }

    #[test]
    fn terminal_mode_uses_the_configured_cli_and_per_agent_resume_flag() {
        let reference = SessionReference {
            agent: "claude".into(),
            id: "session-9".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let probe = windows_workstation();
        let profile = profile_with(
            Platform::Windows,
            &probe,
            &[("claude_program", "claude"), ("claude_mode", "terminal")],
        );
        let plan = build_launch_plan(Agent::Claude, &reference, profile.state(Agent::Claude))
            .expect("plan");
        assert_eq!(plan.program, "claude");
        assert_eq!(plan.args, vec!["--resume", "session-9"]);
    }

    #[test]
    fn desktop_mode_does_not_claim_session_anchoring() {
        let reference = SessionReference {
            agent: "claude".into(),
            id: "session-123".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let probe = windows_workstation()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\claude\claude.exe");
        let profile = profile_with(
            Platform::Windows,
            &probe,
            &[
                ("claude_mode", "desktop"),
                ("claude_desktop_program", "claude"),
            ],
        );
        let plan = build_launch_plan(Agent::Claude, &reference, profile.state(Agent::Claude))
            .expect("plan");
        assert_eq!(plan.program, "claude");
        assert!(plan.args.is_empty());
        assert!(plan.status.contains("不会锚定会话"));
    }

    #[test]
    fn terminal_mode_falls_back_to_installed_ide_when_cli_is_missing() {
        let probe = FakeProbe::new(Platform::Windows)
            .with_env("LOCALAPPDATA", r"C:\Users\Me\AppData\Local")
            .with_env("SYSTEMROOT", r"C:\Windows")
            .with_file(r"C:\Users\Me\AppData\Local\Microsoft\WindowsApps\wt.exe")
            .with_file(r"C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe");
        let profile = profile_with(Platform::Windows, &probe, &[]);
        let state = profile.state(Agent::Codex);
        let TargetResolution::Available { target, fallback } = &state.resolution else {
            panic!("expected a fallback target");
        };
        assert!(matches!(target, LaunchTarget::Ide { program, .. } if program == "code"));
        let note = fallback.as_deref().expect("fallback note");
        assert!(note.contains("未检测到 Codex CLI（codex）"));
        assert!(note.contains("IDE（VS Code）"));
        assert!(state.resolution.hint().contains("（回退）"));
        assert_eq!(state.resolution.detail_value(), "IDE（VS Code）");

        let reference = SessionReference {
            agent: "codex".into(),
            id: "session-123".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let plan = build_launch_plan(Agent::Codex, &reference, state).expect("plan");
        assert_eq!(plan.program, "code");
        assert_eq!(plan.args, vec!["--reuse-window", r"D:\work\demo"]);
        assert!(!plan.terminal);
        assert!(plan.status.starts_with(note));
        assert!(plan.status.contains("IDE（VS Code）"));
    }

    #[test]
    fn ide_mode_auto_and_configured_fallback_follow_detected_ides() {
        let probe = FakeProbe::new(Platform::Windows)
            .with_env("LOCALAPPDATA", r"C:\Users\Me\AppData\Local")
            .with_env("SYSTEMROOT", r"C:\Windows")
            .with_file(r"C:\Users\Me\AppData\Local\Microsoft\WindowsApps\wt.exe")
            .with_file(r"C:\Users\Me\AppData\Local\Programs\cursor\Cursor.exe")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\codex.cmd")
            .with_env("APPDATA", r"C:\Users\Me\AppData\Roaming");

        let profile = profile_with(
            Platform::Windows,
            &probe,
            &[("codex_mode", "ide"), ("ide_program", "auto")],
        );
        let state = profile.state(Agent::Codex);
        assert_eq!(state.resolution.detail_value(), "IDE（Cursor）");
        assert!(state.resolution.note().is_none());

        let profile = profile_with(
            Platform::Windows,
            &probe,
            &[("codex_mode", "ide"), ("ide_program", "code")],
        );
        let state = profile.state(Agent::Codex);
        assert!(matches!(
            &state.resolution,
            TargetResolution::Available { target: LaunchTarget::Ide { program, label }, fallback: Some(note) }
                if program == "cursor" && label == "Cursor" && note.contains("未检测到配置的 IDE（code）")
        ));

        let both =
            probe.with_file(r"C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe");
        let profile = profile_with(
            Platform::Windows,
            &both,
            &[("codex_mode", "ide"), ("ide_program", "auto")],
        );
        assert_eq!(
            profile.state(Agent::Codex).resolution.detail_value(),
            "IDE（VS Code）"
        );
        let profile = profile_with(
            Platform::Windows,
            &both,
            &[("codex_mode", "ide"), ("ide_program", "code")],
        );
        assert_eq!(
            profile.state(Agent::Codex).resolution.detail_value(),
            "IDE（VS Code）"
        );
    }

    #[test]
    fn missing_targets_report_clear_actionable_message() {
        let probe = FakeProbe::new(Platform::Windows);
        let profile = profile_with(Platform::Windows, &probe, &[]);
        let state = profile.state(Agent::Codex);
        let TargetResolution::Unavailable { message } = &state.resolution else {
            panic!("expected unavailable state");
        };
        assert!(message.contains("未检测到 Codex CLI（codex）"));
        assert!(message.contains("未检测到其他可用的打开目标"));
        assert!(message.contains("已检测终端：未检测到；IDE：未检测到；桌面端：未检测到"));
        assert!(message.contains("请在插件设置中检查 codex_mode 与 ide_program"));
        assert_eq!(state.resolution.hint(), "未检测到打开目标");
        assert_eq!(state.resolution.detail_value(), "未检测到可用目标");

        let reference = SessionReference {
            agent: "codex".into(),
            id: "session-123".into(),
            working_directory: String::new(),
            mode: None,
        };
        assert_eq!(
            build_launch_plan(Agent::Codex, &reference, state),
            Err(message.clone())
        );
    }

    #[test]
    fn query_surfaces_resolved_target_and_bounds_detail_items() {
        let probe = windows_workstation();
        let profile = profile_with(Platform::Windows, &probe, &[]);
        let mut sessions: Vec<Session> = (0..20)
            .map(|index| sample_session(Agent::Codex, &format!("session-{index:02}"), 100 + index))
            .collect();
        sessions.push(sample_session(Agent::Claude, "subtitle-hint", 5));
        let items = query_items_for_sessions(sessions, "needle", 50, &profile);
        assert_eq!(items.len(), 21);
        let detail_count = items.iter().filter(|item| item.detail.is_some()).count();
        assert_eq!(detail_count, MAX_DETAIL_ITEMS_PER_QUERY);
        pipit_plugin_sdk::detail::validate_query_items(&items).expect("valid detail contract");
        for item in &items {
            assert!(item.subtitle.contains(" · 终端 · "), "{}", item.subtitle);
        }
        let detail = items[0].detail.as_ref().expect("detail");
        let rendered = format!("{detail:?}");
        assert!(rendered.contains("终端（Windows Terminal）运行 Codex CLI"));
        assert!(rendered.contains("Windows Terminal、命令提示符"));
        assert!(rendered.contains("VS Code"));
        assert!(rendered.contains("codex：已安装"));
        assert!(rendered.contains("codex_mode=terminal"));
        assert!(rendered.contains("ide_program=auto"));
    }

    #[test]
    fn open_mode_setting_is_independent_per_agent() {
        assert_eq!(Agent::Codex.mode_setting(), "codex_mode");
        assert_eq!(Agent::Claude.mode_setting(), "claude_mode");
        assert_eq!(Agent::OpenCode.mode_setting(), "opencode_mode");
    }

    #[test]
    fn settings_keep_old_keys_and_default_new_desktop_program() {
        let legacy = settings_with(&[
            ("codex_mode", "ide"),
            ("claude_mode", "desktop"),
            ("opencode_mode", "terminal"),
            ("codex_program", "codex-custom"),
            ("claude_desktop_program", "Claude Custom"),
            ("ide_program", "cursor"),
        ]);
        assert_eq!(legacy.codex_mode, "ide");
        assert_eq!(legacy.claude_mode, "desktop");
        assert_eq!(legacy.opencode_mode, "terminal");
        assert_eq!(legacy.codex_program, "codex-custom");
        assert_eq!(legacy.claude_desktop_program, "Claude Custom");
        assert_eq!(legacy.ide_program, "cursor");
        // Old configs that never saved opencode_desktop_program use the new default.
        assert_eq!(legacy.opencode_desktop_program, "opencode-desktop");
        assert_eq!(legacy.claude_program, "claude");
        assert_eq!(legacy.codex_desktop_program, "codex");

        let explicit = settings_with(&[("opencode_desktop_program", "opencode")]);
        assert_eq!(explicit.opencode_desktop_program, "opencode");
        // Unknown agent-level mode values still map to terminal.
        assert_eq!(parse_mode("bogus"), Mode::Terminal);
        assert_eq!(parse_mode_override("bogus"), None);
        assert_eq!(parse_mode_override(" Desktop "), Some(Mode::Desktop));
    }

    #[test]
    fn windows_desktop_resolution_rejects_cli_shims_and_accepts_only_exe() {
        let probe = FakeProbe::new(Platform::Windows)
            .with_env("LOCALAPPDATA", r"C:\Users\Me\AppData\Local")
            .with_env("APPDATA", r"C:\Users\Me\AppData\Roaming")
            .with_env("USERPROFILE", r"C:\Users\Me")
            .with_env("PATH", r#"D:\tools;C:\Users\Me\AppData\Roaming\npm"#)
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\codex.cmd")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\opencode.cmd")
            .with_file(r"C:\Users\Me\AppData\Roaming\npm\opencode-desktop.cmd")
            .with_file(r"D:\tools\codex")
            .with_file(r"D:\tools\codex.ps1")
            .with_file(r"D:\tools\codex.bat");
        let detector = ProgramDetector::new(Platform::Windows, &probe);
        assert!(detector.resolve_cli("codex").is_some());
        assert!(detector.resolve_desktop("codex").is_none());
        assert!(detector.resolve_desktop("codex.cmd").is_none());
        assert!(detector.resolve_desktop("codex.ps1").is_none());
        assert!(detector.resolve_desktop("codex.bat").is_none());
        assert!(detector.resolve_desktop("opencode").is_none());
        assert!(detector.resolve_desktop("opencode-desktop").is_none());

        // Expected values go through the same `join` chain as the candidates
        // `resolve_desktop` builds, so the assertions hold on every host OS.
        let local = std::path::Path::new(r"C:\Users\Me\AppData\Local");
        let with_exe = probe
            .clone()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\opencode-desktop.exe")
            .with_file(r"D:\tools\custom-desktop.exe");
        let detector = ProgramDetector::new(Platform::Windows, &with_exe);
        assert_eq!(
            detector.resolve_desktop("opencode-desktop"),
            Some(local.join("Programs").join("opencode-desktop.exe"))
        );
        assert_eq!(
            detector.resolve_desktop("custom-desktop"),
            Some(std::path::Path::new(r"D:\tools").join("custom-desktop.exe"))
        );

        let dir_layout = probe
            .clone()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\codex\codex.exe");
        let detector = ProgramDetector::new(Platform::Windows, &dir_layout);
        assert_eq!(
            detector.resolve_desktop("codex"),
            Some(local.join("Programs").join("codex").join("codex.exe"))
        );
    }

    #[test]
    fn desktop_defaults_and_manifest_cover_opencode_desktop() {
        let manifest = include_str!("../manifest.pipit");
        assert!(manifest.starts_with("PIPIT-PLUGIN-V5"));
        assert!(manifest.contains("version = 0.5.0"));
        assert_eq!(
            manifest.matches("inline = true").count(),
            1,
            "only the top-level agent-sessions scope opts into inline"
        );
        let process_spawn = manifest
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with("process_spawn ="))
            .expect("process_spawn permission line");
        let programs: Vec<&str> = process_spawn
            .split_once('=')
            .expect("permission assignment")
            .1
            .split(',')
            .map(str::trim)
            .collect();
        assert!(programs.contains(&"opencode-desktop"));
        assert!(programs.contains(&"opencode"));
        assert!(
            manifest.contains("default = opencode-desktop"),
            "manifest default for opencode_desktop_program"
        );

        let probe = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_app_bundle("/Applications/OpenCode.app");
        let detector = ProgramDetector::new(Platform::MacOs, &probe);
        assert_eq!(
            detector.resolve_desktop("opencode-desktop"),
            Some(std::path::PathBuf::from("/Applications/OpenCode.app"))
        );
        assert_eq!(
            detector.resolve_desktop("opencode"),
            Some(std::path::PathBuf::from("/Applications/OpenCode.app"))
        );
    }

    #[test]
    fn windows_desktop_mode_never_launches_cli_shims() {
        let probe = windows_workstation();
        let profile = profile_with(Platform::Windows, &probe, &[("codex_mode", "desktop")]);
        let state = profile.state(Agent::Codex);
        let TargetResolution::Available { target, fallback } = &state.resolution else {
            panic!("expected a fallback target");
        };
        assert!(matches!(target, LaunchTarget::Terminal { .. }));
        let note = fallback.as_deref().expect("fallback note");
        assert!(note.contains("未检测到桌面端程序（codex）"));
        assert!(note.contains("终端（Windows Terminal）"));
        assert_eq!(
            state.resolution.detail_value(),
            "终端（Windows Terminal）运行 Codex CLI"
        );
    }

    #[test]
    fn windows_desktop_mode_uses_detected_exe() {
        let probe = windows_workstation()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\opencode-desktop.exe");
        let profile = profile_with(Platform::Windows, &probe, &[("opencode_mode", "desktop")]);
        let state = profile.state(Agent::OpenCode);
        assert_eq!(state.resolution.detail_value(), "桌面端（OpenCode）");
        let reference = SessionReference {
            agent: "opencode".into(),
            id: "ses-1".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let plan = build_launch_plan(Agent::OpenCode, &reference, state).expect("plan");
        assert_eq!(plan.program, "opencode-desktop");
        assert!(plan.args.is_empty());
        assert!(!plan.terminal);
        assert!(plan.status.contains("桌面端（OpenCode）"));
    }

    #[test]
    fn macos_detection_orders_ghostty_wezterm_before_terminal() {
        let probe = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app")
            .with_app_bundle("/Applications/WezTerm.app")
            .with_app_bundle("/Users/me/Applications/Ghostty.app")
            .with_app_bundle("/Applications/Warp.app");
        let detection = Detection::detect(Platform::MacOs, &probe);
        let programs: Vec<_> = detection
            .terminals
            .iter()
            .map(|terminal| terminal.program.as_str())
            .collect();
        assert_eq!(programs, ["ghostty.app", "wezterm.app", "terminal.app"]);
        assert_eq!(
            detection.terminal_summary(),
            "Ghostty.app、WezTerm.app、Terminal.app"
        );
        assert_eq!(detection.terminal_label().as_deref(), Some("Ghostty.app"));
        assert_eq!(
            detection.current_terminal_summary(),
            "Ghostty.app（自动检测）"
        );

        let with_iterm = probe.with_app_bundle("/Applications/iTerm.app");
        let detection = Detection::detect(Platform::MacOs, &with_iterm);
        let programs: Vec<_> = detection
            .terminals
            .iter()
            .map(|terminal| terminal.program.as_str())
            .collect();
        assert_eq!(
            programs,
            ["iterm.app", "ghostty.app", "wezterm.app", "terminal.app"]
        );
        assert_eq!(detection.terminal_label().as_deref(), Some("iTerm.app"));
    }

    #[test]
    fn macos_pipit_terminal_override_follows_host_rules() {
        let base = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app")
            .with_app_bundle("/Applications/iTerm.app")
            .with_app_bundle("/Applications/WezTerm.app")
            .with_app_bundle("/Applications/Ghostty.app");

        let named = base.clone().with_env("PIPIT_TERMINAL", "WezTerm");
        let detection = Detection::detect(Platform::MacOs, &named);
        assert_eq!(detection.terminal_label().as_deref(), Some("WezTerm.app"));
        assert_eq!(
            detection.current_terminal_summary(),
            "WezTerm.app（PIPIT_TERMINAL）"
        );
        let programs: Vec<_> = detection
            .terminals
            .iter()
            .map(|terminal| terminal.program.as_str())
            .collect();
        assert_eq!(
            programs,
            ["iterm.app", "ghostty.app", "wezterm.app", "terminal.app"]
        );

        let path_probe = base
            .clone()
            .with_app_bundle("/Users/me/Applications/Ghostty.app")
            .with_env("PIPIT_TERMINAL", "/Users/me/Applications/Ghostty.app");
        let detection = Detection::detect(Platform::MacOs, &path_probe);
        assert_eq!(detection.terminal_label().as_deref(), Some("Ghostty.app"));
        assert_eq!(
            detection.current_terminal_summary(),
            "Ghostty.app（PIPIT_TERMINAL）"
        );

        let tilde_probe = base
            .clone()
            .with_app_bundle("/Users/me/Applications/Ghostty.app")
            .with_env("PIPIT_TERMINAL", "~/Applications/Ghostty.app");
        assert_eq!(
            Detection::detect(Platform::MacOs, &tilde_probe)
                .terminal_label()
                .as_deref(),
            Some("Ghostty.app")
        );

        // Warp only opens directories, so it can never be chosen for commands.
        let warp_override = base
            .clone()
            .with_app_bundle("/Applications/Warp.app")
            .with_env("PIPIT_TERMINAL", "Warp");
        let detection = Detection::detect(Platform::MacOs, &warp_override);
        assert_eq!(detection.terminal_label().as_deref(), Some("iTerm.app"));
        assert_eq!(
            detection.current_terminal_summary(),
            "iTerm.app（自动检测）"
        );

        // Uninstalled or unknown overrides fall back to the first installed.
        let missing = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_env("PIPIT_TERMINAL", "Ghostty")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app")
            .with_app_bundle("/Applications/iTerm.app");
        let detection = Detection::detect(Platform::MacOs, &missing);
        assert_eq!(detection.terminal_label().as_deref(), Some("iTerm.app"));
        assert_eq!(
            detection.current_terminal_summary(),
            "iTerm.app（自动检测）"
        );
        let unknown = missing.clone().with_env("PIPIT_TERMINAL", "Alacritty");
        assert_eq!(
            Detection::detect(Platform::MacOs, &unknown)
                .terminal_label()
                .as_deref(),
            Some("iTerm.app")
        );

        let warp_only = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_env("PIPIT_TERMINAL", "Warp")
            .with_app_bundle("/Applications/Warp.app");
        let detection = Detection::detect(Platform::MacOs, &warp_only);
        assert!(detection.terminals.is_empty());
        assert_eq!(detection.terminal_summary(), "未检测到");
        assert_eq!(detection.current_terminal_summary(), "未检测到");
        assert_eq!(detection.terminal_label(), None);
        let error =
            resolve_terminal_target(Agent::Codex, "codex", true, &detection, Platform::MacOs)
                .expect_err("no command-capable terminal");
        assert!(
            error.contains(
                "未检测到可用终端（iTerm.app / Ghostty.app / WezTerm.app / Terminal.app）"
            )
        );
    }

    #[test]
    fn macos_detail_shows_current_terminal_and_source() {
        let probe = FakeProbe::new(Platform::MacOs)
            .with_env("HOME", "/Users/me")
            .with_env("PIPIT_TERMINAL", "Ghostty")
            .with_env("PATH", "/opt/homebrew/bin")
            .with_file("/opt/homebrew/bin/codex")
            .with_app_bundle("/Applications/Ghostty.app")
            .with_app_bundle("/System/Applications/Utilities/Terminal.app");
        let profile = profile_with(Platform::MacOs, &probe, &[("codex_mode", "terminal")]);
        let session = sample_session(Agent::Codex, "session-mac", 5);
        let item = query_item(&session, &profile, true).expect("item");
        pipit_plugin_sdk::detail::validate_query_items(std::slice::from_ref(&item))
            .expect("valid query item");
        let rendered = format!("{:?}", item.detail.as_ref().expect("detail"));
        assert!(rendered.contains("当前终端"));
        assert!(rendered.contains("Ghostty.app（PIPIT_TERMINAL）"));
        assert!(rendered.contains("Ghostty.app、Terminal.app"));
        assert!(item.subtitle.contains("终端 ·"));

        let reference = SessionReference {
            agent: "codex".into(),
            id: "session-mac".into(),
            working_directory: r"D:\work\demo".into(),
            mode: None,
        };
        let state = launch_state_for_reference(
            Agent::Codex,
            &reference,
            &profile.settings,
            &profile.detection,
            Platform::MacOs,
            &probe,
        );
        let plan = build_launch_plan(Agent::Codex, &reference, &state).expect("plan");
        assert!(plan.terminal);
        assert!(plan.status.contains("终端（Ghostty.app）"));
    }

    #[test]
    fn reference_mode_overrides_agent_default_and_invalid_mode_uses_default() {
        let probe = windows_workstation()
            .with_file(r"C:\Users\Me\AppData\Local\Programs\codex.exe")
            .with_file(r"C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe");
        let settings = settings_with(&[("codex_mode", "terminal"), ("ide_program", "code")]);
        let detection = Detection::detect(Platform::Windows, &probe);
        let make_reference = |mode: Option<&str>| SessionReference {
            agent: "codex".into(),
            id: "session-123".into(),
            working_directory: r"D:\work\demo".into(),
            mode: mode.map(str::to_owned),
        };
        let plan_for = |reference: &SessionReference| {
            let state = launch_state_for_reference(
                Agent::Codex,
                reference,
                &settings,
                &detection,
                Platform::Windows,
                &probe,
            );
            build_launch_plan(Agent::Codex, reference, &state).expect("plan")
        };
        let default_reference = make_reference(None);
        let default_plan = plan_for(&default_reference);
        assert_eq!(default_plan.program, "codex");
        assert_eq!(default_plan.args, ["resume", "session-123"]);
        assert!(default_plan.terminal);

        for mode in ["ide", " IDE "] {
            let reference = make_reference(Some(mode));
            let plan = plan_for(&reference);
            assert_eq!(plan.program, "code");
            assert_eq!(plan.args, ["--reuse-window", r"D:\work\demo"]);
            assert!(!plan.terminal);
        }

        let desktop_reference = make_reference(Some("desktop"));
        let desktop_plan = plan_for(&desktop_reference);
        assert_eq!(desktop_plan.program, "codex");
        assert!(desktop_plan.args.is_empty());
        assert!(!desktop_plan.terminal);
        assert!(desktop_plan.status.contains("桌面端（Codex）"));

        // Unrecognized values keep the agent default instead of forcing a mode.
        for invalid in ["", "bogus", " terminal-ish "] {
            let reference = make_reference(Some(invalid));
            let plan = plan_for(&reference);
            assert_eq!(plan.program, default_plan.program);
            assert_eq!(plan.args, default_plan.args);
            assert_eq!(plan.terminal, default_plan.terminal);
            assert_eq!(plan.status, default_plan.status);
        }

        // The override also wins when the agent default is another mode.
        let ide_default = settings_with(&[("codex_mode", "ide"), ("ide_program", "code")]);
        let reference = make_reference(Some("terminal"));
        let state = launch_state_for_reference(
            Agent::Codex,
            &reference,
            &ide_default,
            &detection,
            Platform::Windows,
            &probe,
        );
        let plan = build_launch_plan(Agent::Codex, &reference, &state).expect("plan");
        assert_eq!(plan.program, "codex");
        assert_eq!(plan.args, ["resume", "session-123"]);
        assert!(plan.terminal);
    }

    #[test]
    fn legacy_action_arguments_without_mode_keep_working() {
        let legacy = r#"{"agent":"codex","id":"session-1","working_directory":"D:\\work\\demo"}"#;
        let reference: SessionReference = serde_json::from_str(legacy).expect("legacy reference");
        assert_eq!(reference.agent, "codex");
        assert_eq!(reference.id, "session-1");
        assert_eq!(reference.working_directory, r"D:\work\demo");
        assert!(reference.mode.is_none());

        // Primary action arguments keep the legacy shape without a mode field.
        let serialized = serde_json::to_string(&reference).expect("serialize");
        assert_eq!(serialized, legacy);

        let with_mode: SessionReference = serde_json::from_str(
            r#"{"agent":"codex","id":"session-1","working_directory":"D:\\work\\demo","mode":"desktop"}"#,
        )
        .expect("reference with mode");
        assert_eq!(with_mode.mode.as_deref(), Some("desktop"));
        assert!(
            serde_json::to_string(&with_mode)
                .expect("serialize mode")
                .contains(r#""mode":"desktop""#)
        );

        let probe = windows_workstation();
        let settings = settings_with(&[("codex_mode", "ide"), ("ide_program", "code")]);
        let detection = Detection::detect(Platform::Windows, &probe);
        let state = launch_state_for_reference(
            Agent::Codex,
            &reference,
            &settings,
            &detection,
            Platform::Windows,
            &probe,
        );
        let plan = build_launch_plan(Agent::Codex, &reference, &state).expect("plan");
        assert_eq!(plan.program, "code");
        assert_eq!(plan.args, ["--reuse-window", r"D:\work\demo"]);
    }

    #[test]
    fn query_items_offer_the_two_other_modes_as_secondary_and_detail_actions() {
        let probe =
            windows_workstation().with_file(r"C:\Users\Me\AppData\Local\Programs\codex.exe");
        let profile = profile_with(Platform::Windows, &probe, &[]);
        let session = sample_session(Agent::Codex, "session-42", 100);
        let item = query_item(&session, &profile, true).expect("item");
        pipit_plugin_sdk::detail::validate_query_items(std::slice::from_ref(&item))
            .expect("valid query item");
        assert_eq!(item.secondary_actions.len(), 2);
        let modes: Vec<String> = item
            .secondary_actions
            .iter()
            .map(|spec| {
                assert!(spec.label.chars().count() <= 64);
                assert!(
                    spec.label.chars().count()
                        <= pipit_plugin_sdk::detail::MAX_DYNAMIC_ACTION_LABEL_CHARS
                );
                assert!(
                    spec.label.len() <= pipit_plugin_sdk::detail::MAX_DYNAMIC_ACTION_LABEL_BYTES
                );
                assert_eq!(spec.action_kind, "plugin_command");
                assert_eq!(spec.action_value, "open");
                let reference: SessionReference =
                    serde_json::from_str(&spec.action_argument).expect("argument");
                assert_eq!(reference.agent, "codex");
                assert_eq!(reference.id, "session-42");
                assert_eq!(reference.working_directory, session.working_directory);
                reference.mode.expect("mode override")
            })
            .collect();
        assert_eq!(modes, ["ide", "desktop"]);

        // Each secondary action argument launches through the execute path.
        for spec in &item.secondary_actions {
            let reference: SessionReference =
                serde_json::from_str(&spec.action_argument).expect("argument");
            let state = launch_state_for_reference(
                Agent::Codex,
                &reference,
                &profile.settings,
                &profile.detection,
                Platform::Windows,
                &probe,
            );
            let plan = build_launch_plan(Agent::Codex, &reference, &state).expect("plan");
            match reference.mode.as_deref() {
                Some("ide") => {
                    assert_eq!(plan.program, "code");
                    assert_eq!(plan.args, ["--reuse-window", r"D:\work\demo"]);
                    assert!(!plan.terminal);
                }
                Some("desktop") => {
                    assert_eq!(plan.program, "codex");
                    assert!(plan.args.is_empty());
                    assert!(!plan.terminal);
                    assert!(plan.status.contains("桌面端（Codex）"));
                }
                other => panic!("unexpected mode {other:?}"),
            }
        }

        let detail = item.detail.as_ref().expect("detail");
        assert_eq!(detail.actions.len(), item.secondary_actions.len());
        for (action, spec) in detail.actions.iter().zip(&item.secondary_actions) {
            assert!(!action.primary);
            assert_eq!(&action.spec, spec);
        }
        let rendered = format!("{detail:?}");
        assert!(rendered.contains("当前终端"));
        assert!(rendered.contains("Windows Terminal（自动检测）"));

        // When the agent default is IDE, the offered modes are terminal and desktop.
        let ide_profile = profile_with(Platform::Windows, &probe, &[("codex_mode", "ide")]);
        let item = query_item(&session, &ide_profile, true).expect("item");
        let modes: Vec<String> = item
            .secondary_actions
            .iter()
            .map(|spec| {
                serde_json::from_str::<SessionReference>(&spec.action_argument)
                    .expect("argument")
                    .mode
                    .expect("mode")
            })
            .collect();
        assert_eq!(modes, ["terminal", "desktop"]);
    }

    mod opencode_sqlite_tests {
        use super::*;
        use std::{
            fs,
            path::{Path, PathBuf},
            sync::atomic::{AtomicU64, Ordering},
        };

        static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(1);

        struct TempDir {
            path: PathBuf,
        }

        impl TempDir {
            fn new(label: &str) -> Self {
                let path = std::env::temp_dir().join(format!(
                    "pipit-agent-sessions-{label}-{}-{}",
                    std::process::id(),
                    NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
                ));
                let _ = fs::remove_dir_all(&path);
                fs::create_dir_all(&path).expect("create temp directory");
                Self { path }
            }

            fn path(&self) -> &Path {
                &self.path
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.path);
            }
        }

        fn create_session_table(conn: &Connection, table: &str) {
            conn.execute_batch(&format!(
                "CREATE TABLE \"{table}\" (id TEXT, title TEXT, directory TEXT, time_updated INTEGER)"
            ))
            .expect("create session table");
        }

        fn insert_session_row(
            conn: &Connection,
            table: &str,
            id: &str,
            title: &str,
            directory: &str,
            updated: i64,
        ) {
            conn.execute(
                &format!(
                    "INSERT INTO \"{table}\" (id, title, directory, time_updated) \
                     VALUES (?1, ?2, ?3, ?4)"
                ),
                rusqlite::params![id, title, directory, updated],
            )
            .expect("insert session row");
        }

        fn session(id: &str, title: &str, directory: &str, updated: u64) -> Session {
            Session {
                agent: Agent::OpenCode,
                id: id.to_owned(),
                title: title.to_owned(),
                working_directory: directory.to_owned(),
                updated_unix_ms: updated,
            }
        }

        #[test]
        fn reads_session_table_only() {
            let dir = TempDir::new("session-only");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session");
                insert_session_row(
                    &conn,
                    "session",
                    "ses-session-only",
                    "Session table only",
                    "/work/session-table",
                    1000,
                );
            }
            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-session-only");
            assert_eq!(sessions[0].title, "Session table only");
            assert_eq!(sessions[0].working_directory, "/work/session-table");
            assert_eq!(sessions[0].updated_unix_ms, 1000);
        }

        #[test]
        fn reads_session_v2_table_only() {
            let dir = TempDir::new("session-v2-only");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session_v2");
                insert_session_row(
                    &conn,
                    "session_v2",
                    "ses-v2-only",
                    "Session v2 table only",
                    "/work/v2",
                    2000,
                );
            }
            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-v2-only");
            assert_eq!(sessions[0].title, "Session v2 table only");
            assert_eq!(sessions[0].updated_unix_ms, 2000);
        }

        #[test]
        fn merges_both_tables_by_id_with_newer_time_and_v2_tie_break() {
            let dir = TempDir::new("merge-tables");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session");
                create_session_table(&conn, "session_v2");
                insert_session_row(&conn, "session", "shared-tie", "Old tie", "/old", 100);
                insert_session_row(&conn, "session_v2", "shared-tie", "V2 tie", "/v2", 100);
                insert_session_row(
                    &conn,
                    "session",
                    "session-newer",
                    "Session newer",
                    "/s",
                    500,
                );
                insert_session_row(&conn, "session_v2", "session-newer", "V2 older", "/v2", 400);
                insert_session_row(&conn, "session_v2", "v2-newer", "V2 newer", "/v2", 700);
                insert_session_row(&conn, "session", "v2-newer", "Session older", "/s", 600);
            }
            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 3);
            assert_eq!(sessions[0].id, "v2-newer");
            assert_eq!(sessions[0].title, "V2 newer");
            assert_eq!(sessions[1].id, "session-newer");
            assert_eq!(sessions[1].title, "Session newer");
            assert_eq!(sessions[2].id, "shared-tie");
            assert_eq!(sessions[2].title, "V2 tie");
            assert_eq!(sessions[2].working_directory, "/v2");
        }

        #[test]
        fn empty_titles_and_directories_use_existing_fallback_without_id_or_body_search() {
            let dir = TempDir::new("empty-title");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session_v2");
                insert_session_row(
                    &conn,
                    "session_v2",
                    "ses-visible",
                    "Refactor SQLite cache",
                    "D:\\private-project",
                    200,
                );
                insert_session_row(&conn, "session_v2", "ses-empty", "", "", 100);
                conn.execute_batch(
                    "CREATE TABLE session_message (session_id TEXT, data TEXT); \
                     INSERT INTO session_message VALUES ('ses-visible', 'bodyonly secret');",
                )
                .expect("create message table");
            }
            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 2);
            let visible = sessions
                .iter()
                .find(|session| session.id == "ses-visible")
                .expect("visible session");
            assert_eq!(visible.title, "Refactor SQLite cache");
            let empty = sessions
                .iter()
                .find(|session| session.id == "ses-empty")
                .expect("empty session");
            assert_eq!(empty.title, "未命名会话");
            assert_eq!(empty.working_directory, "");

            let profile = profile_with(Platform::Windows, &FakeProbe::new(Platform::Windows), &[]);
            assert_eq!(
                query_items_for_sessions(sessions.clone(), "refactor", 10, &profile).len(),
                1
            );
            assert!(
                query_items_for_sessions(sessions.clone(), "ses-visible", 10, &profile).is_empty()
            );
            assert!(
                query_items_for_sessions(sessions.clone(), "private-project", 10, &profile)
                    .is_empty()
            );
            assert!(
                query_items_for_sessions(sessions.clone(), "bodyonly", 10, &profile).is_empty()
            );
            assert!(query_items_for_sessions(sessions.clone(), "secret", 10, &profile).is_empty());
            assert!(
                query_items_for_sessions(sessions.clone(), "ses-empty", 10, &profile).is_empty()
            );
            assert!(query_items_for_sessions(sessions, "empty", 10, &profile).is_empty());
        }

        #[test]
        fn caps_database_rows_at_400_and_query_limit_at_50() {
            let dir = TempDir::new("limits");
            let path = dir.path().join("opencode.db");
            {
                let mut conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session_v2");
                let tx = conn.transaction().expect("begin");
                for index in 0..420i64 {
                    tx.execute(
                        "INSERT INTO \"session_v2\" (id, title, directory, time_updated) \
                         VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![
                            format!("ses-{index:03}"),
                            format!("Needle session {index}"),
                            format!("/work/{index}"),
                            1000 + index
                        ],
                    )
                    .expect("insert bulk row");
                }
                tx.commit().expect("commit");
            }
            let sessions = merge_opencode_sessions(Vec::new(), load_opencode_database(&path));
            assert_eq!(sessions.len(), MAX_OPENCODE_SESSIONS);
            assert_eq!(sessions[0].id, "ses-419");
            assert_eq!(sessions[399].id, "ses-020");

            let profile = profile_with(Platform::Windows, &FakeProbe::new(Platform::Windows), &[]);
            assert_eq!(
                query_items_for_sessions(sessions.clone(), "needle", 50, &profile).len(),
                50
            );
            assert_eq!(
                query_items_for_sessions(sessions.clone(), "needle", 100, &profile).len(),
                50
            );
            assert_eq!(
                query_items_for_sessions(sessions, "needle", 7, &profile).len(),
                7
            );
        }

        #[test]
        fn wal_committed_rows_are_read_without_modifying_or_checkpointing_db() {
            let dir = TempDir::new("wal");
            let path = dir.path().join("opencode.db");
            let writer = Connection::open(&path).expect("create db");
            let mode: String = writer
                .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
                .expect("enable wal");
            assert_eq!(mode.to_ascii_lowercase(), "wal");
            create_session_table(&writer, "session_v2");
            insert_session_row(
                &writer,
                "session_v2",
                "ses-wal",
                "Committed WAL session",
                "/work/wal",
                500,
            );
            let wal_path = PathBuf::from(format!("{}-wal", path.to_string_lossy()));
            assert!(wal_path.is_file(), "WAL sidecar should exist");
            let db_before = fs::read(&path).expect("read db before");
            let wal_before = fs::read(&wal_path).expect("read wal before");
            assert!(!wal_before.is_empty(), "WAL should hold committed row");

            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-wal");
            assert_eq!(sessions[0].title, "Committed WAL session");

            assert_eq!(fs::read(&path).expect("read db after"), db_before);
            assert_eq!(fs::read(&wal_path).expect("read wal after"), wal_before);
            assert!(wal_path.is_file(), "read must not checkpoint WAL away");
            drop(writer);
        }

        #[test]
        fn connection_is_read_only_and_query_only_and_leaves_db_bytes_unchanged() {
            let dir = TempDir::new("readonly");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session_v2");
                insert_session_row(&conn, "session_v2", "ses-1", "Read only", "/work", 10);
            }
            let before = fs::read(&path).expect("read before");
            let conn = open_opencode_connection(&path).expect("read-only connection");
            let query_only: i64 = conn
                .query_row("PRAGMA query_only", [], |row| row.get(0))
                .expect("query_only pragma");
            assert_eq!(query_only, 1);
            assert!(
                conn.execute_batch("CREATE TABLE forbidden (x TEXT)")
                    .is_err()
            );
            assert!(
                conn.execute_batch("UPDATE session_v2 SET title = 'changed'")
                    .is_err()
            );
            assert!(conn.execute_batch("DELETE FROM session_v2").is_err());
            drop(conn);
            assert_eq!(fs::read(&path).expect("read after"), before);

            let sessions = load_opencode_database(&path);
            assert_eq!(sessions.len(), 1);
            assert_eq!(fs::read(&path).expect("read after load"), before);
        }

        #[test]
        fn degrades_on_missing_tables_columns_and_abnormal_types() {
            let dir = TempDir::new("degrade");
            let missing_tables = dir.path().join("missing-tables.db");
            {
                let conn = Connection::open(&missing_tables).expect("create db");
                conn.execute_batch("CREATE TABLE unrelated (name TEXT)")
                    .expect("unrelated table");
            }
            assert!(load_opencode_database(&missing_tables).is_empty());

            let missing_column = dir.path().join("missing-column.db");
            {
                let conn = Connection::open(&missing_column).expect("create db");
                conn.execute_batch(
                    "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER); \
                     CREATE TABLE session_v2 (id TEXT, title TEXT, directory TEXT, time_updated INTEGER);",
                )
                .expect("create partial schema");
                insert_session_row(
                    &conn,
                    "session_v2",
                    "ses-v2-ok",
                    "V2 still readable",
                    "/work",
                    20,
                );
            }
            let sessions = load_opencode_database(&missing_column);
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-v2-ok");

            let bad_types = dir.path().join("bad-types.db");
            {
                let conn = Connection::open(&bad_types).expect("create db");
                conn.execute_batch(
                    "CREATE TABLE session_v2 (id, title, directory, time_updated); \
                     INSERT INTO session_v2 (id, title, directory, time_updated) VALUES \
                     (7, 'Numeric id', '/work', 10), \
                     ('ses-bad-title', 42, '/work', 20), \
                     ('ses-bad-dir', 'Title', x'00', 30), \
                     ('ses-bad-time', 'Title', '/work', 'oops'), \
                     ('ses-good', 'Good session', '/work', 40), \
                     ('ses-null-title', NULL, '/work', 50), \
                     ('ses-null-dir', 'Null directory', NULL, 60);",
                )
                .expect("insert abnormal rows");
            }
            let sessions = load_opencode_database(&bad_types);
            let ids: Vec<&str> = sessions.iter().map(|session| session.id.as_str()).collect();
            assert_eq!(ids, ["ses-null-dir", "ses-null-title", "ses-good"]);
            assert_eq!(sessions[0].working_directory, "");
            assert_eq!(sessions[1].title, "未命名会话");
        }

        #[test]
        fn degrades_on_corrupt_truncated_and_locked_databases() {
            let dir = TempDir::new("corrupt");
            let corrupt = dir.path().join("corrupt.db");
            fs::write(&corrupt, b"not a sqlite database").expect("write corrupt");
            assert!(load_opencode_database(&corrupt).is_empty());

            let valid = dir.path().join("valid.db");
            {
                let conn = Connection::open(&valid).expect("create valid db");
                create_session_table(&conn, "session_v2");
                insert_session_row(&conn, "session_v2", "ses-1", "Title", "/work", 10);
            }
            let valid_bytes = fs::read(&valid).expect("read valid bytes");
            let truncated = dir.path().join("truncated.db");
            fs::write(&truncated, &valid_bytes[..32.min(valid_bytes.len())])
                .expect("write truncated");
            assert!(load_opencode_database(&truncated).is_empty());

            let locked = dir.path().join("locked.db");
            let writer = Connection::open(&locked).expect("create locked db");
            create_session_table(&writer, "session");
            insert_session_row(&writer, "session", "ses-locked", "Locked", "/work", 10);
            writer.execute_batch("BEGIN EXCLUSIVE").expect("lock db");
            let started = Instant::now();
            let sessions = load_opencode_database(&locked);
            let elapsed = started.elapsed();
            let _ = writer.execute_batch("ROLLBACK");
            assert!(sessions.is_empty());
            assert!(
                elapsed < Duration::from_secs(1),
                "locked database must not block: {elapsed:?}"
            );
        }

        #[test]
        fn legacy_json_and_database_merge_by_id_and_newer_wins() {
            let legacy = vec![
                session("shared", "Legacy title", "/legacy", 100),
                session("legacy-only", "Legacy only", "/legacy", 200),
            ];
            let database = vec![
                session("shared", "DB same time", "/db", 100),
                session("db-only", "DB only", "/db", 300),
            ];
            let merged = merge_opencode_sessions(legacy.clone(), database);
            let by_id: HashMap<_, _> = merged
                .iter()
                .map(|session| (session.id.as_str(), session))
                .collect();
            assert_eq!(by_id.len(), 3);
            assert_eq!(by_id["shared"].title, "Legacy title");
            assert_eq!(by_id["legacy-only"].title, "Legacy only");
            assert_eq!(by_id["db-only"].title, "DB only");

            let newer =
                merge_opencode_sessions(legacy, vec![session("shared", "DB newer", "/db", 101)]);
            assert_eq!(newer.len(), 2);
            let shared = newer
                .iter()
                .find(|session| session.id == "shared")
                .expect("shared session");
            assert_eq!(shared.title, "DB newer");
            assert_eq!(shared.working_directory, "/db");
            assert_eq!(shared.updated_unix_ms, 101);

            let parsed = parse_opencode_session(
                br#"{"id":"json-1","title":"Legacy JSON session","directory":"/legacy","time":{"updated":50}}"#,
                "fixture.json",
                1,
            )
            .expect("parse legacy JSON");
            assert_eq!(parsed.id, "json-1");
            assert_eq!(parsed.title, "Legacy JSON session");
        }

        #[test]
        fn old_host_path_service_absence_falls_back_to_legacy_json() {
            let legacy = vec![session("legacy", "Legacy result", "/legacy", 10)];
            let database = load_opencode_database_from_host_with(false, |_| {
                panic!("resolve_read_path must not be called when service is unavailable")
            });
            assert!(database.is_empty());
            let merged = merge_opencode_sessions(legacy.clone(), database);
            assert_eq!(merged, legacy);

            let mut requested = Vec::new();
            let unavailable = load_opencode_database_from_host_with(true, |path| {
                requested.push(path.to_owned());
                Err("path service unavailable".to_owned())
            });
            assert!(unavailable.is_empty());
            assert_eq!(requested, OPENCODE_DB_PATHS);
        }

        #[test]
        fn host_path_service_resolves_fixed_opencode_db_candidate() {
            let dir = TempDir::new("host-resolve");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session_v2");
                insert_session_row(
                    &conn,
                    "session_v2",
                    "ses-host",
                    "Host resolved session",
                    "/work",
                    42,
                );
            }
            let mut first_request = None;
            let sessions = load_opencode_database_from_host_with(true, |requested| {
                if first_request.is_none() {
                    first_request = Some(requested.to_owned());
                }
                if requested == OPENCODE_DB_PATHS[0] {
                    Ok(path.to_string_lossy().into_owned())
                } else {
                    Err("path does not exist".to_owned())
                }
            });
            assert_eq!(first_request.as_deref(), Some(OPENCODE_DB_PATHS[0]));
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-host");
        }

        #[test]
        fn opencode_database_falls_back_to_next_platform_candidate() {
            if OPENCODE_DB_PATHS.len() < 2 {
                return;
            }
            let dir = TempDir::new("host-resolve-fallback");
            let path = dir.path().join("opencode.db");
            {
                let conn = Connection::open(&path).expect("create db");
                create_session_table(&conn, "session");
                insert_session_row(&conn, "session", "ses-fallback", "Fallback", "/work", 7);
            }
            let mut requested = Vec::new();
            let sessions = load_opencode_database_from_host_with(true, |candidate| {
                requested.push(candidate.to_owned());
                if candidate == OPENCODE_DB_PATHS[0] {
                    Err("missing".to_owned())
                } else {
                    Ok(path.to_string_lossy().into_owned())
                }
            });
            assert_eq!(requested.len(), 2);
            assert_eq!(requested[0], OPENCODE_DB_PATHS[0]);
            assert_eq!(requested[1], OPENCODE_DB_PATHS[1]);
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, "ses-fallback");
        }

        #[test]
        fn manifest_authorizes_only_exact_opencode_db_and_legacy_session_root() {
            let manifest = include_str!("../manifest.pipit");
            let permissions_line = manifest
                .lines()
                .map(str::trim)
                .find(|line| line.starts_with("filesystem_read ="))
                .expect("filesystem_read permission line");
            let roots: Vec<&str> = permissions_line
                .split_once('=')
                .expect("permission assignment")
                .1
                .split(',')
                .map(str::trim)
                .collect();
            assert!(roots.contains(&"~/.local/share/opencode/opencode.db"));
            assert!(roots.contains(&"~/.local/share/opencode/storage/session"));
            assert!(roots.contains(&"~/Library/Application Support/opencode/opencode.db"));
            assert!(roots.contains(&"~/Library/Application Support/opencode/storage/session"));
            assert!(roots.contains(&"~/AppData/Roaming/opencode/opencode.db"));
            assert!(roots.contains(&"~/AppData/Roaming/opencode/storage/session"));
            let opencode_roots: Vec<_> = roots
                .iter()
                .copied()
                .filter(|root| root.contains("opencode"))
                .collect();
            assert_eq!(
                opencode_roots,
                [
                    "~/AppData/Roaming/opencode/storage/session",
                    "~/AppData/Roaming/opencode/opencode.db",
                    "~/Library/Application Support/opencode/storage/session",
                    "~/Library/Application Support/opencode/opencode.db",
                    "~/.local/share/opencode/storage/session",
                    "~/.local/share/opencode/opencode.db"
                ]
            );
            assert!(!roots.iter().any(|root| root.contains("auth.json")));
            assert!(!roots.iter().any(|root| {
                root.ends_with("/opencode") || root.trim_end_matches('/').ends_with("/opencode")
            }));
            assert!(!manifest.contains("auth.json"));
        }
    }
}
