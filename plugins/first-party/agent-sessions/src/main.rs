use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

use pipit_plugin_sdk::{ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest, host};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCAN_TTL: Duration = Duration::from_secs(5);
const MAX_SCAN_FILES_PER_AGENT: usize = 120;
const MAX_SESSION_PREFIX_BYTES: u32 = 64 * 1024;
const MAX_SESSION_INDEX_BYTES: u32 = 256 * 1024;
const MAX_TITLE_CHARS: usize = 120;
const MAX_TITLE_BYTES: usize = 256;
const MAX_SUBTITLE_BYTES: usize = 512;
const MAX_QUERY_ID_BYTES: usize = 128;
const MAX_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Agent {
    Codex,
    Claude,
    OpenCode,
}

impl Agent {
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

    fn cli_setting(self) -> &'static str {
        match self {
            Self::Codex => "codex_program",
            Self::Claude => "claude_program",
            Self::OpenCode => "opencode_program",
        }
    }

    fn desktop_setting(self) -> &'static str {
        match self {
            Self::Codex => "codex_desktop_program",
            Self::Claude => "claude_desktop_program",
            Self::OpenCode => "opencode_desktop_program",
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
}

#[derive(Debug, PartialEq, Eq)]
struct LaunchPlan {
    program: String,
    args: Vec<String>,
    terminal: bool,
    status: String,
}

#[derive(Default)]
struct AgentSessionsPlugin {
    codex: AgentCache,
    claude: AgentCache,
    opencode: AgentCache,
}

#[derive(Default)]
struct AgentCache {
    sessions: Vec<Session>,
    loaded_at: Option<Instant>,
}

impl AgentSessionsPlugin {
    fn cache_mut(&mut self, agent: Agent) -> &mut AgentCache {
        match agent {
            Agent::Codex => &mut self.codex,
            Agent::Claude => &mut self.claude,
            Agent::OpenCode => &mut self.opencode,
        }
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
            let stale = cache
                .loaded_at
                .is_none_or(|loaded_at| loaded_at.elapsed() >= SCAN_TTL);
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
        let tokens: Vec<String> = req
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let limit = usize::from(req.limit.clamp(1, 50));
        let mut ranked: Vec<_> = self
            .sessions(agent_filter)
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
            .filter_map(|(_, session)| query_item(&session))
            .collect()
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let reference: SessionReference = match serde_json::from_str(&req.argument) {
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
        let mode = host::get_setting(agent.mode_setting())
            .ok()
            .flatten()
            .unwrap_or_else(|| "terminal".to_owned());
        let plan = build_launch_plan(agent, &reference, &mode, |key, default| {
            host::get_setting(key)
                .ok()
                .flatten()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| default.to_owned())
        });
        let working_directory = (!reference.working_directory.trim().is_empty())
            .then_some(reference.working_directory.as_str());
        if let Err(error) =
            host::spawn_process(&plan.program, &plan.args, working_directory, plan.terminal)
        {
            return ActionResponse {
                status: format!("启动失败：{error}"),
                ..ActionResponse::default()
            };
        }
        ActionResponse {
            status: plan.status,
            ..ActionResponse::default()
        }
    }
}

fn query_item(session: &Session) -> Option<QueryItem> {
    let reference = SessionReference {
        agent: session.agent.id().to_owned(),
        id: session.id.clone(),
        working_directory: session.working_directory.clone(),
    };
    let action_argument = serde_json::to_string(&reference).ok()?;
    if action_argument.len() > MAX_ACTION_ARGUMENT_BYTES {
        return None;
    }
    let project = session
        .working_directory
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("未记录项目目录");
    Some(QueryItem {
        id: truncate_utf8(
            &format!("{}:{}", session.agent.id(), session.id),
            MAX_QUERY_ID_BYTES,
        ),
        title: session.title.clone(),
        subtitle: truncate_utf8(
            &format!(
                "{} · {} · {}",
                session.agent.label(),
                project,
                short_session_id(&session.id)
            ),
            MAX_SUBTITLE_BYTES,
        ),
        icon_kind: "code".to_owned(),
        action_kind: "plugin_command".to_owned(),
        action_value: "open".to_owned(),
        action_argument,
    })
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

fn build_launch_plan(
    agent: Agent,
    reference: &SessionReference,
    mode: &str,
    setting: impl Fn(&str, &str) -> String,
) -> LaunchPlan {
    match mode.trim().to_ascii_lowercase().as_str() {
        "ide" => {
            let program = setting("ide_program", "code");
            let mut args = Vec::new();
            if !reference.working_directory.trim().is_empty() {
                let lower = program.to_ascii_lowercase();
                if lower.starts_with("code") || lower.starts_with("cursor") {
                    args.push("--reuse-window".to_owned());
                }
                args.push(reference.working_directory.clone());
            }
            LaunchPlan {
                program,
                args,
                terminal: false,
                status: "已在 IDE 打开项目；IDE 模式不保证定位到具体会话".to_owned(),
            }
        }
        "desktop" => LaunchPlan {
            program: setting(agent.desktop_setting(), agent.id()),
            args: Vec::new(),
            terminal: false,
            status: "已启动桌面端；桌面端没有稳定的会话定位协议，因此不会锚定会话".to_owned(),
        },
        _ => {
            let resume_args = match agent {
                Agent::Codex => vec!["resume".to_owned()],
                Agent::Claude => vec!["--resume".to_owned()],
                Agent::OpenCode => vec!["--session".to_owned()],
            };
            let mut args = resume_args;
            args.push(reference.id.clone());
            LaunchPlan {
                program: setting(agent.cli_setting(), agent.id()),
                args,
                terminal: true,
                status: format!("已在终端恢复 {} 会话", agent.label()),
            }
        }
    }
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
    let Ok(entries) = host::list_files("~/.local/share/opencode/storage/session", 5, 1000) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .into_iter()
        .filter(|entry| !entry.is_directory && extension_eq(&entry.path, "json"))
        .collect();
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

fn parse_codex_session(bytes: &[u8], path: &str, modified: u64) -> Option<Session> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines();
    let metadata: Value = serde_json::from_str(lines.next()?.trim()).ok()?;
    let payload = &metadata["payload"];
    let id = payload["id"]
        .as_str()
        .filter(|value| !value.is_empty())
        .or_else(|| metadata["session_id"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| file_stem(path));
    let working_directory = payload["cwd"]
        .as_str()
        .or_else(|| metadata["cwd"].as_str())
        .unwrap_or("")
        .to_owned();
    let mut title = String::new();
    for line in lines.take(160) {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let record_payload = &record["payload"];
        if record["type"] == "response_item"
            && record_payload["type"] == "message"
            && record_payload["role"] == "user"
            && let Some(text) = message_content_text(record_payload)
        {
            title = text;
            break;
        }
        if record["type"] == "event_msg"
            && record_payload["type"] == "user_message"
            && let Some(text) = record_payload["message"].as_str()
        {
            title = text.to_owned();
            break;
        }
    }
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
        let item = query_item(&session).expect("item");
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
        };
        let plan = build_launch_plan(Agent::Codex, &reference, "terminal", |_, default| {
            default.to_owned()
        });
        assert_eq!(plan.program, "codex");
        assert_eq!(plan.args, vec!["resume", "session-123"]);
        assert!(plan.terminal);
    }

    #[test]
    fn desktop_mode_does_not_claim_session_anchoring() {
        let reference = SessionReference {
            agent: "claude".into(),
            id: "session-123".into(),
            working_directory: r"D:\work\demo".into(),
        };
        let plan = build_launch_plan(Agent::Claude, &reference, "desktop", |key, default| {
            if key == "claude_desktop_program" {
                "Claude".to_owned()
            } else {
                default.to_owned()
            }
        });
        assert_eq!(plan.program, "Claude");
        assert!(plan.args.is_empty());
        assert!(plan.status.contains("不会锚定会话"));
    }

    #[test]
    fn open_mode_setting_is_independent_per_agent() {
        assert_eq!(Agent::Codex.mode_setting(), "codex_mode");
        assert_eq!(Agent::Claude.mode_setting(), "claude_mode");
        assert_eq!(Agent::OpenCode.mode_setting(), "opencode_mode");
    }
}
