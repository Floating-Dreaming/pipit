//! First-party web search plugin: read-only browser history search (inline)
//! and per-engine search URL suggestions that open in the default browser.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use pipit_plugin_sdk::{ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest, host};
use rusqlite::{Connection, OpenFlags, params};

const MAX_QUERY_BYTES: usize = 256;
const MAX_QUERY_CHARS: usize = 128;
const MAX_HISTORY_RESULTS: usize = 10;
const PER_DB_LIMIT: usize = 12;
const MAX_SQL_SCAN_ROWS: usize = 240;
const MAX_LIST_ENTRIES: u16 = 400;
const MAX_SOURCES: usize = 48;
const DB_BUSY_TIMEOUT_MS: u64 = 80;
const MAX_COPY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 160;
const MAX_URL_BYTES: usize = 2048;
const MAX_SUBTITLE_BYTES: usize = 300;
const CHROMIUM_EPOCH_OFFSET_US: i64 = 11_644_473_600_000_000;
const MAC_EPOCH_OFFSET_US: i64 = 978_307_200_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DbKind {
    Chromium,
    Firefox,
    Safari,
}

impl DbKind {
    fn file_name(self) -> &'static str {
        match self {
            Self::Chromium => "History",
            Self::Firefox => "places.sqlite",
            Self::Safari => "History.db",
        }
    }
}

/// Declared `filesystem_read` roots, paired with the browser database layout
/// they contain. Missing directories are skipped silently.
const HISTORY_ROOTS: &[(&str, DbKind)] = &[
    ("~/AppData/Local/Google/Chrome/User Data", DbKind::Chromium),
    ("~/AppData/Local/Microsoft/Edge/User Data", DbKind::Chromium),
    (
        "~/AppData/Local/BraveSoftware/Brave-Browser/User Data",
        DbKind::Chromium,
    ),
    ("~/AppData/Local/Chromium/User Data", DbKind::Chromium),
    (
        "~/AppData/Roaming/Mozilla/Firefox/Profiles",
        DbKind::Firefox,
    ),
    ("~/Library/Safari", DbKind::Safari),
    (
        "~/Library/Application Support/Google/Chrome",
        DbKind::Chromium,
    ),
    (
        "~/Library/Application Support/Microsoft Edge",
        DbKind::Chromium,
    ),
    (
        "~/Library/Application Support/BraveSoftware/Brave-Browser",
        DbKind::Chromium,
    ),
    ("~/Library/Application Support/Chromium", DbKind::Chromium),
    (
        "~/Library/Application Support/Firefox/Profiles",
        DbKind::Firefox,
    ),
];

struct SearchEngine {
    scope: &'static str,
    name: &'static str,
    base_url: &'static str,
}

const ENGINES: &[SearchEngine] = &[
    SearchEngine {
        scope: "google",
        name: "Google",
        base_url: "https://www.google.com/search?q=",
    },
    SearchEngine {
        scope: "bing",
        name: "Bing",
        base_url: "https://www.bing.com/search?q=",
    },
    SearchEngine {
        scope: "baidu",
        name: "百度",
        base_url: "https://www.baidu.com/s?wd=",
    },
    SearchEngine {
        scope: "github",
        name: "GitHub",
        base_url: "https://github.com/search?q=",
    },
    SearchEngine {
        scope: "wiki",
        name: "维基百科",
        base_url: "https://zh.wikipedia.org/w/index.php?search=",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryHit {
    title: String,
    url: String,
    sort_us: i64,
}

#[derive(Default)]
struct WebSearchPlugin;

impl PipitPlugin for WebSearchPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let scope = req.scope_id.trim();
        let query = req.query.trim();
        if !valid_query(query) {
            return Vec::new();
        }
        if scope == "history" {
            let limit = usize::from(req.limit).clamp(1, MAX_HISTORY_RESULTS);
            return search_history(query, limit);
        }
        let Some(engine) = ENGINES.iter().find(|engine| engine.scope == scope) else {
            return Vec::new();
        };
        if query.is_empty() {
            return vec![QueryItem {
                id: format!("guide:{scope}"),
                title: format!("用 {} 搜索网页", engine.name),
                subtitle: "输入关键词后回车，将在默认浏览器打开搜索页面".to_owned(),
                icon_kind: "search".to_owned(),
                action_kind: "fill_query".to_owned(),
                action_value: "pipit".to_owned(),
                action_argument: String::new(),
                secondary_actions: Vec::new(),
                detail: None,
            }];
        }
        vec![engine_item(engine, query)]
    }

    fn execute(&mut self, _req: ActionRequest) -> ActionResponse {
        ActionResponse {
            status: "网页搜索与浏览器历史结果通过回车直接打开，不需要执行外部进程".to_owned(),
            ..ActionResponse::default()
        }
    }
}

fn valid_query(query: &str) -> bool {
    query.len() <= MAX_QUERY_BYTES
        && query.chars().count() <= MAX_QUERY_CHARS
        && !query.chars().any(char::is_control)
}

fn engine_item(engine: &SearchEngine, query: &str) -> QueryItem {
    let url = format!("{}{}", engine.base_url, percent_encode(query));
    QueryItem {
        id: format!("search:{}", engine.scope),
        title: format!("用 {} 搜索：{}", engine.name, query),
        subtitle: url.clone(),
        icon_kind: "search".to_owned(),
        action_kind: "open_url".to_owned(),
        action_value: url,
        action_argument: String::new(),
        secondary_actions: Vec::new(),
        detail: None,
    }
}

fn percent_encode(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len() * 3);
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn search_history(query: &str, limit: usize) -> Vec<QueryItem> {
    if !host::path_service_available() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (kind, path) in discover_history_sources() {
        hits.extend(search_source(kind, &path, query));
    }
    history_items(hits, limit)
}

/// Chromium keeps its history in `<root>/Default/History` or
/// `<root>/Profile N/History`; Firefox/Safari profile folders are arbitrary.
fn profile_dir_candidate(kind: DbKind, name: &str) -> bool {
    match kind {
        DbKind::Chromium => {
            name.eq_ignore_ascii_case("Default")
                || name
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Profile "))
        }
        DbKind::Firefox | DbKind::Safari => true,
    }
}

fn is_history_file(kind: DbKind, path: &str, is_directory: bool) -> bool {
    if is_directory {
        return false;
    }
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(kind.file_name()))
}

fn discover_history_sources() -> Vec<(DbKind, String)> {
    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for (root, kind) in HISTORY_ROOTS {
        // 只浅层列出根目录，再逐个候选档案目录浅层查找历史库。此前对整棵
        // User Data 做深度 3 的遍历会被 Cache / component 等目录耗尽条目上限
        // （按名称倒序先进入 ZxcvbnData 等目录），真实机器上永远找不到
        // Default\History，历史搜索恒为 0 条。
        let Ok(entries) = host::list_files(root, 0, MAX_LIST_ENTRIES) else {
            continue;
        };
        for entry in &entries {
            if is_history_file(*kind, &entry.path, entry.is_directory)
                && seen.insert(entry.path.clone())
            {
                sources.push((*kind, entry.path.clone()));
                if sources.len() >= MAX_SOURCES {
                    return sources;
                }
            }
        }
        for entry in &entries {
            if !entry.is_directory {
                continue;
            }
            let name = Path::new(&entry.path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if !profile_dir_candidate(*kind, name) {
                continue;
            }
            let Ok(inner) = host::list_files(&entry.path, 0, MAX_LIST_ENTRIES) else {
                continue;
            };
            for file in inner {
                if is_history_file(*kind, &file.path, file.is_directory)
                    && seen.insert(file.path.clone())
                {
                    sources.push((*kind, file.path.clone()));
                    if sources.len() >= MAX_SOURCES {
                        return sources;
                    }
                }
            }
        }
    }
    sources
}

fn history_items(mut hits: Vec<HistoryHit>, limit: usize) -> Vec<QueryItem> {
    hits.sort_by(|left, right| {
        right
            .sort_us
            .cmp(&left.sort_us)
            .then_with(|| left.url.cmp(&right.url))
    });
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for hit in hits {
        if !seen.insert(hit.url.clone()) {
            continue;
        }
        let subtitle = domain_or_url(&hit.url);
        items.push(QueryItem {
            id: format!("history:{}", items.len()),
            title: hit.title,
            subtitle,
            icon_kind: "web".to_owned(),
            action_kind: "open_url".to_owned(),
            action_value: hit.url,
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        });
        if items.len() >= limit {
            break;
        }
    }
    items
}

fn search_source(kind: DbKind, path: &str, query: &str) -> Vec<HistoryHit> {
    let Ok(resolved) = host::resolve_read_path(path) else {
        return Vec::new();
    };
    let resolved = Path::new(&resolved);
    if let Some(connection) = open_read_only(resolved)
        && let Some(hits) = query_database_checked(kind, &connection, query)
    {
        return hits;
    }
    // The live database is locked or being written by a running browser. Copy
    // a bounded snapshot to a temporary file and query that instead.
    let Some(snapshot) = copy_snapshot(resolved) else {
        return Vec::new();
    };
    let hits = open_read_only(&snapshot)
        .and_then(|connection| query_database_checked(kind, &connection, query))
        .unwrap_or_default();
    let _ = std::fs::remove_file(&snapshot);
    let _ = std::fs::remove_file(format!("{}-wal", snapshot.display()));
    hits
}

fn open_read_only(path: &Path) -> Option<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    connection
        .busy_timeout(Duration::from_millis(DB_BUSY_TIMEOUT_MS))
        .ok()?;
    connection.execute_batch("PRAGMA query_only = ON;").ok()?;
    Some(connection)
}

fn copy_snapshot(path: &Path) -> Option<std::path::PathBuf> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_COPY_BYTES {
        return None;
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let target = std::env::temp_dir().join(format!(
        "pipit-history-{}-{unique}.sqlite",
        std::process::id()
    ));
    std::fs::copy(path, &target).ok()?;
    let wal = format!("{}-wal", path.display());
    if let Ok(wal_metadata) = std::fs::metadata(&wal)
        && wal_metadata.is_file()
        && wal_metadata.len() > 0
        && wal_metadata.len() <= MAX_COPY_BYTES
    {
        let _ = std::fs::copy(&wal, format!("{}-wal", target.display()));
    }
    Some(target)
}

#[cfg(test)]
fn query_database(kind: DbKind, connection: &Connection, query: &str) -> Vec<HistoryHit> {
    query_database_checked(kind, connection, query).unwrap_or_default()
}

/// Runs the per-browser history query. `None` means the database could not be
/// read (for example `database is locked` while the browser is writing), so
/// the caller can fall back to a snapshot copy; `Some(vec![])` is a successful
/// query with no matches.
fn query_database_checked(
    kind: DbKind,
    connection: &Connection,
    query: &str,
) -> Option<Vec<HistoryHit>> {
    let sql = match kind {
        DbKind::Chromium => {
            "SELECT title, url, CAST(COALESCE(last_visit_time, 0) AS INTEGER) FROM urls \
             WHERE title LIKE ?1 ESCAPE '\\' OR url LIKE ?1 ESCAPE '\\' \
             ORDER BY last_visit_time DESC LIMIT ?2"
        }
        DbKind::Firefox => {
            "SELECT COALESCE(title, ''), url, CAST(COALESCE(last_visit_date, 0) AS INTEGER) FROM moz_places \
             WHERE COALESCE(title, '') LIKE ?1 ESCAPE '\\' OR url LIKE ?1 ESCAPE '\\' \
             ORDER BY COALESCE(last_visit_date, 0) DESC LIMIT ?2"
        }
        DbKind::Safari => {
            "SELECT COALESCE(v.title, ''), i.url, CAST(COALESCE(v.visit_time, 0) AS INTEGER) \
             FROM history_items i LEFT JOIN history_visits v ON v.history_item = i.id \
             WHERE COALESCE(v.title, '') LIKE ?1 ESCAPE '\\' OR i.url LIKE ?1 ESCAPE '\\' \
             ORDER BY COALESCE(v.visit_time, 0) DESC LIMIT ?2"
        }
    };
    let Ok(mut statement) = connection.prepare(sql) else {
        return None;
    };
    let pattern = like_pattern(query);
    let Ok(rows) = statement.query_map(params![pattern, MAX_SQL_SCAN_ROWS as i64], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<i64>>(2)?.unwrap_or(0),
        ))
    }) else {
        return None;
    };
    let needle = query.to_lowercase();
    let mut hits = Vec::new();
    for row in rows {
        let Ok((title, url, raw_time)) = row else {
            return None;
        };
        let url = url.unwrap_or_default().trim().to_owned();
        if !is_http_url(&url) {
            continue;
        }
        let raw_title = title.unwrap_or_default().trim().to_owned();
        let title = if raw_title.is_empty() {
            url.clone()
        } else {
            raw_title
        };
        if !title.to_lowercase().contains(&needle) && !url.to_lowercase().contains(&needle) {
            continue;
        }
        hits.push(HistoryHit {
            title: truncate(&title, MAX_TITLE_CHARS),
            url: truncate(&url, MAX_URL_BYTES),
            sort_us: normalize_time(kind, raw_time),
        });
        if hits.len() >= PER_DB_LIMIT {
            break;
        }
    }
    Some(hits)
}

fn like_pattern(query: &str) -> String {
    let mut pattern = String::with_capacity(query.len() + 2);
    pattern.push('%');
    for character in query.chars() {
        if matches!(character, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

fn normalize_time(kind: DbKind, raw: i64) -> i64 {
    if raw <= 0 {
        return 0;
    }
    match kind {
        DbKind::Chromium => (raw - CHROMIUM_EPOCH_OFFSET_US).max(0),
        DbKind::Firefox => raw,
        DbKind::Safari => raw
            .saturating_mul(1_000_000)
            .saturating_add(MAC_EPOCH_OFFSET_US),
    }
}

fn is_http_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > MAX_URL_BYTES
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn domain_or_url(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority.split(':').next().unwrap_or_default();
    let host = host.trim_start_matches("www.").to_ascii_lowercase();
    let subtitle = if host.is_empty() {
        url.to_owned()
    } else {
        host
    };
    truncate(&subtitle, MAX_SUBTITLE_BYTES)
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<WebSearchPlugin>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_memory() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    #[test]
    fn engines_return_open_url_search_items() {
        let cases = [
            (
                "google",
                "rust lang",
                "https://www.google.com/search?q=rust%20lang",
            ),
            ("bing", "rust", "https://www.bing.com/search?q=rust"),
            (
                "baidu",
                "天气",
                "https://www.baidu.com/s?wd=%E5%A4%A9%E6%B0%94",
            ),
            ("github", "pipit", "https://github.com/search?q=pipit"),
            (
                "wiki",
                "rust",
                "https://zh.wikipedia.org/w/index.php?search=rust",
            ),
        ];
        for (scope, query, expected_url) in cases {
            let items = WebSearchPlugin.query(QueryRequest {
                scope_id: scope.into(),
                query: query.into(),
                limit: 10,
            });
            assert_eq!(items.len(), 1, "{scope}");
            assert_eq!(items[0].action_kind, "open_url");
            assert_eq!(items[0].action_value, expected_url);
            assert!(items[0].title.contains(query));
        }
    }

    #[test]
    fn engine_empty_query_returns_fill_query_guide() {
        let items = WebSearchPlugin.query(QueryRequest {
            scope_id: "google".into(),
            query: String::new(),
            limit: 10,
        });
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].action_kind, "fill_query");
    }

    #[test]
    fn chromium_history_matches_title_or_url_case_insensitively() {
        let connection = open_memory();
        connection
            .execute_batch(
                "CREATE TABLE urls (title TEXT, url TEXT, last_visit_time INTEGER);\
                 INSERT INTO urls VALUES ('Rust Programming Language', 'https://www.rust-lang.org/', 13300000000000001);\
                 INSERT INTO urls VALUES ('Example', 'https://example.com/rust-guide', 13300000000000002);\
                 INSERT INTO urls VALUES ('Bookmarks', 'chrome://bookmarks/', 13300000000000003);\
                 INSERT INTO urls VALUES ('Other', 'https://other.test/', 13300000000000004);",
            )
            .unwrap();
        let hits = query_database(DbKind::Chromium, &connection, "RUST");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].url, "https://example.com/rust-guide");
        assert_eq!(hits[1].title, "Rust Programming Language");
        assert!(hits.iter().all(|hit| is_http_url(&hit.url)));
    }

    #[test]
    fn history_discovery_targets_profile_dirs_and_history_files() {
        assert!(profile_dir_candidate(DbKind::Chromium, "Default"));
        assert!(profile_dir_candidate(DbKind::Chromium, "Profile 1"));
        assert!(profile_dir_candidate(DbKind::Chromium, "profile 12"));
        assert!(!profile_dir_candidate(DbKind::Chromium, "ZxcvbnData"));
        assert!(!profile_dir_candidate(DbKind::Chromium, "Cache"));
        assert!(profile_dir_candidate(
            DbKind::Firefox,
            "abcd.default-release"
        ));
        assert!(is_history_file(
            DbKind::Chromium,
            "C:/x/Default/History",
            false
        ));
        assert!(!is_history_file(
            DbKind::Chromium,
            "C:/x/Default/History",
            true
        ));
        assert!(!is_history_file(
            DbKind::Chromium,
            "C:/x/Default/History-journal",
            false
        ));
        assert!(is_history_file(
            DbKind::Firefox,
            "C:/x/Profiles/a/places.sqlite",
            false
        ));
        assert!(is_history_file(
            DbKind::Safari,
            "C:/x/Safari/History.db",
            false
        ));
    }

    #[test]
    fn firefox_and_safari_schemas_are_queried() {
        let firefox = open_memory();
        firefox
            .execute_batch(
                "CREATE TABLE moz_places (title TEXT, url TEXT, last_visit_date INTEGER);\
                 INSERT INTO moz_places VALUES ('Mozilla', 'https://www.mozilla.org/zh-CN/', 1700000000000001);\
                 INSERT INTO moz_places VALUES (NULL, 'https://null-title.test/mozilla', NULL);",
            )
            .unwrap();
        let hits = query_database(DbKind::Firefox, &firefox, "mozilla");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].sort_us, 1700000000000001);

        let safari = open_memory();
        safari
            .execute_batch(
                "CREATE TABLE history_items (id INTEGER PRIMARY KEY, url TEXT);\
                 CREATE TABLE history_visits (id INTEGER PRIMARY KEY, history_item INTEGER, title TEXT, visit_time REAL);\
                 INSERT INTO history_items VALUES (1, 'https://www.apple.com/cn/');\
                 INSERT INTO history_visits VALUES (1, 1, 'Apple 中国', 700000000);",
            )
            .unwrap();
        let hits = query_database(DbKind::Safari, &safari, "apple");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Apple 中国");
        assert_eq!(hits[0].sort_us, 700_000_000_000_000 + MAC_EPOCH_OFFSET_US);
    }

    #[test]
    fn history_items_sort_dedup_and_truncate() {
        let hits = vec![
            HistoryHit {
                title: "Old".into(),
                url: "https://old.test/".into(),
                sort_us: 1,
            },
            HistoryHit {
                title: "New".into(),
                url: "https://www.new.test/path?x=1".into(),
                sort_us: 3,
            },
            HistoryHit {
                title: "Dup".into(),
                url: "https://www.new.test/path?x=1".into(),
                sort_us: 2,
            },
        ];
        let items = history_items(hits, MAX_HISTORY_RESULTS);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "New");
        assert_eq!(items[0].subtitle, "new.test");
        assert_eq!(items[0].action_kind, "open_url");
        assert_eq!(items[0].action_value, "https://www.new.test/path?x=1");
        assert_eq!(items[1].title, "Old");
    }

    #[test]
    fn empty_query_lists_recent_history_newest_first() {
        let connection = open_memory();
        connection
            .execute_batch(
                "CREATE TABLE urls (title TEXT, url TEXT, last_visit_time INTEGER);\
                 INSERT INTO urls VALUES ('Older', 'https://older.test/', 100);\
                 INSERT INTO urls VALUES ('Newest', 'https://newest.test/', 300);\
                 INSERT INTO urls VALUES ('Middle', 'https://middle.test/', 200);\
                 INSERT INTO urls VALUES ('Internal', 'chrome://settings/', 400);",
            )
            .unwrap();
        let hits = query_database(DbKind::Chromium, &connection, "");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].title, "Newest");
        assert_eq!(hits[1].title, "Middle");
        assert_eq!(hits[2].title, "Older");
    }

    #[test]
    fn like_pattern_escapes_wildcards_and_domain_is_extracted() {
        assert_eq!(like_pattern("100%_\\"), "%100\\%\\_\\\\%");
        assert_eq!(
            domain_or_url("https://user@www.example.com:8443/a"),
            "example.com"
        );
        assert_eq!(domain_or_url("http://localhost/"), "localhost");
        assert!(is_http_url("https://ok.test/"));
        assert!(!is_http_url("javascript:alert(1)"));
        assert!(!is_http_url("https://bad url/"));
    }
}
