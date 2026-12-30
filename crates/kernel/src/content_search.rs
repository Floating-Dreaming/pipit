use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use pipit_catalog::SearchText;

use crate::file_index;

const MAX_DEPTH: usize = 5;
const MAX_SCANNED_FILES: usize = 1_500;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_HITS: usize = 50;
const MAX_SNIPPET_CHARS: usize = 96;

/// Debounce before the implicit query-level content scan starts. Longer than
/// the plugin/query debounce so ordinary typing never launches a scan in the
/// main process; the scan only runs when the user pauses on a query.
pub const QUERY_CONTENT_SCAN_DEBOUNCE: Duration = Duration::from_millis(650);

/// Bounded scan budget for one content search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentSearchLimits {
    pub max_scanned_files: usize,
    pub max_file_bytes: u64,
}

/// Full budget for explicit `in:` / `find:` content searches.
pub const FULL_CONTENT_SEARCH_LIMITS: ContentSearchLimits = ContentSearchLimits {
    max_scanned_files: MAX_SCANNED_FILES,
    max_file_bytes: MAX_FILE_BYTES,
};

/// Smaller budget for the implicit all-scope scan that keeps tab counts fresh
/// in the background; keeps the main process responsive on large home folders.
pub const QUERY_CONTENT_SEARCH_LIMITS: ContentSearchLimits = ContentSearchLimits {
    max_scanned_files: 300,
    max_file_bytes: 160 * 1024,
};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentMatch {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub line_number: usize,
    pub snippet: String,
    pub score: i32,
}

pub fn parse_content_query(query: &str) -> Option<&str> {
    let trimmed = query.trim();
    let lower = trimmed.to_lowercase();
    if let Some(rest) = lower.strip_prefix("in:") {
        return Some(trimmed.get(trimmed.len() - rest.len()..)?.trim());
    }
    if let Some(rest) = lower.strip_prefix("find:") {
        return Some(trimmed.get(trimmed.len() - rest.len()..)?.trim());
    }
    if let Some(rest) = trimmed.strip_prefix("内容:") {
        return Some(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix("内容：") {
        return Some(rest.trim());
    }
    None
}

pub fn search_content(needle: &str, cancelled: &AtomicBool) -> Vec<ContentMatch> {
    search_content_with_limits(needle, cancelled, FULL_CONTENT_SEARCH_LIMITS)
}

pub fn search_content_with_limits(
    needle: &str,
    cancelled: &AtomicBool,
    limits: ContentSearchLimits,
) -> Vec<ContentMatch> {
    let needle = needle.trim();
    if needle.chars().count() < 2 {
        return Vec::new();
    }
    let terms = normalized_terms(needle);
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut scanned_files = 0usize;
    for root in file_index::search_roots() {
        search_directory(
            &root,
            0,
            &terms,
            cancelled,
            &mut scanned_files,
            &mut hits,
            limits,
        );
        if cancelled.load(Ordering::Relaxed) || scanned_files >= limits.max_scanned_files {
            break;
        }
    }
    hits.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.line_number.cmp(&right.line_number))
    });
    hits.truncate(MAX_HITS);
    hits
}

#[allow(clippy::too_many_arguments)]
fn search_directory(
    dir: &Path,
    depth: usize,
    terms: &[String],
    cancelled: &AtomicBool,
    scanned_files: &mut usize,
    hits: &mut Vec<ContentMatch>,
    limits: ContentSearchLimits,
) {
    if depth > MAX_DEPTH
        || cancelled.load(Ordering::Relaxed)
        || *scanned_files >= limits.max_scanned_files
    {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.take(500).flatten() {
        if cancelled.load(Ordering::Relaxed) || *scanned_files >= limits.max_scanned_files {
            return;
        }
        let file_name = entry.file_name();
        let name_lossy = file_name.to_string_lossy();
        if should_skip_entry(&name_lossy) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            search_directory(
                &path,
                depth + 1,
                terms,
                cancelled,
                scanned_files,
                hits,
                limits,
            );
            continue;
        }
        if !file_type.is_file() || !is_text_extension(&path) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.len() == 0 || metadata.len() > limits.max_file_bytes {
            continue;
        }
        *scanned_files += 1;
        if let Some((line_number, snippet, line_score)) = find_in_file_scored(&path, terms) {
            let display_name = path.file_name().map_or_else(
                || name_lossy.into_owned(),
                |v| v.to_string_lossy().into_owned(),
            );
            let filename_score = filename_match_score(&path, terms).unwrap_or(0);
            let id = (1_u64 << 62) | fnv1a64(path.to_string_lossy().to_lowercase().as_bytes());
            hits.push(ContentMatch {
                id,
                name: display_name,
                path,
                line_number,
                snippet,
                score: line_score.saturating_add(filename_score),
            });
        }
    }
}

#[cfg(test)]
fn find_in_file(path: &Path, needle_lower: &str) -> Option<(usize, String)> {
    let terms = normalized_terms(needle_lower);
    find_in_file_scored(path, &terms).map(|(line_number, snippet, _)| (line_number, snippet))
}

fn find_in_file_scored(path: &Path, terms: &[String]) -> Option<(usize, String, i32)> {
    let bytes = fs::read(path).ok()?;
    if bytes.iter().take(4_096).any(|b| *b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut best: Option<(usize, String, i32)> = None;
    for (index, line) in text.lines().enumerate() {
        let Some(score) = line_match_score(line, terms) else {
            continue;
        };
        let score = score.saturating_add(
            i32::try_from(40usize.saturating_sub(index).min(10)).unwrap_or_default(),
        );
        if best
            .as_ref()
            .is_some_and(|(_, _, best_score)| *best_score >= score)
        {
            continue;
        }
        best = Some((index + 1, compact_snippet(line), score));
    }
    best
}

#[cfg(test)]
fn line_matches(line: &str, needle: &str) -> bool {
    let terms = normalized_terms(needle);
    line_match_score(line, &terms).is_some()
}

fn normalized_terms(needle: &str) -> Vec<String> {
    needle
        .split_whitespace()
        .filter(|term| !term.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn compact_snippet(line: &str) -> String {
    let compact = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= MAX_SNIPPET_CHARS {
        return compact;
    }
    let mut truncated = compact
        .chars()
        .take(MAX_SNIPPET_CHARS - 1)
        .collect::<String>();
    truncated.push('…');
    truncated
}

fn line_match_score(line: &str, terms: &[String]) -> Option<i32> {
    if terms.is_empty() {
        return None;
    }
    if line.is_ascii() {
        let lower = line.to_ascii_lowercase();
        if terms
            .iter()
            .filter(|term| term.is_ascii() && term.chars().count() > 2)
            .any(|term| !lower.contains(term))
        {
            return None;
        }
    }

    let mut best: Option<i32> = None;
    for window in indexed_windows(line) {
        let Some(score) = indexed_window_match_score(window, terms) else {
            continue;
        };
        let score = score.saturating_add(context_bonus(window, terms));
        best = Some(best.map_or(score, |current| current.max(score)));
    }
    best
}

fn indexed_window_match_score(window: &str, terms: &[String]) -> Option<i32> {
    let indexed = SearchText::from_text(window);
    let mut total = 0i32;
    for term in terms {
        total = total.saturating_add(indexed.match_score(term)?);
    }
    Some(total)
}

fn context_bonus(window: &str, terms: &[String]) -> i32 {
    let lower = window.to_lowercase();
    let mut bonus = 0i32;
    for term in terms {
        if !term.is_ascii() {
            continue;
        }
        let mut edge_score = 0i32;
        for word in lower.split(|character: char| !character.is_ascii_alphanumeric()) {
            let score = if word == term {
                16
            } else if word.starts_with(term) {
                12
            } else if word.ends_with(term) {
                8
            } else {
                0
            };
            edge_score = edge_score.max(score);
        }
        bonus = bonus.saturating_add(edge_score);
        bonus = bonus.saturating_add(
            i32::try_from(lower.match_indices(term).take(4).count() * 2).unwrap_or_default(),
        );
        if let Some(position) = lower.find(term) {
            bonus = bonus.saturating_add(
                i32::try_from((24usize.saturating_sub(position.min(24))) / 6).unwrap_or_default(),
            );
        }
    }
    bonus
}

fn filename_match_score(path: &Path, terms: &[String]) -> Option<i32> {
    let stem = path.file_stem()?.to_string_lossy();
    let indexed = SearchText::from_text(&stem);
    let mut score = 40i32;
    for term in terms {
        score = score.saturating_add(indexed.match_score(term)? / 4);
    }
    Some(score)
}

fn indexed_windows(text: &str) -> Vec<&str> {
    const WINDOW_CHARS: usize = 96;
    const WINDOW_STEP_CHARS: usize = 48;

    let boundaries = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let char_count = boundaries.len().saturating_sub(1);
    if char_count <= WINDOW_CHARS {
        return vec![text];
    }

    let mut windows = Vec::new();
    let mut start = 0usize;
    loop {
        let end = (start + WINDOW_CHARS).min(char_count);
        windows.push(&text[boundaries[start]..boundaries[end]]);
        if end == char_count {
            break;
        }
        start += WINDOW_STEP_CHARS;
    }
    windows
}

fn is_text_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "txt"
                    | "md"
                    | "rs"
                    | "py"
                    | "js"
                    | "ts"
                    | "tsx"
                    | "jsx"
                    | "json"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "ini"
                    | "conf"
                    | "log"
                    | "csv"
                    | "html"
                    | "css"
                    | "sql"
                    | "xml"
            )
        })
}

fn should_skip_entry(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower.starts_with("wxid_")
        || matches!(
            lower.as_str(),
            "node_modules" | "target" | "cache" | "temp" | "tmp" | "logs" | "gpucache" | "crashpad"
        )
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::AtomicBool,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{
        ContentSearchLimits, FULL_CONTENT_SEARCH_LIMITS, QUERY_CONTENT_SEARCH_LIMITS, find_in_file,
        is_text_extension, line_matches, parse_content_query, search_directory,
    };

    #[test]
    fn parses_content_search_prefixes() {
        assert_eq!(parse_content_query("in: hello world"), Some("hello world"));
        assert_eq!(parse_content_query("find:Cargo"), Some("Cargo"));
        assert_eq!(parse_content_query("内容: 微信"), Some("微信"));
        assert_eq!(parse_content_query("内容：测试"), Some("测试"));
        assert_eq!(parse_content_query("hello"), None);
    }

    #[test]
    fn searches_text_files_and_skips_binary_and_disallowed_extensions() {
        assert!(is_text_extension(std::path::Path::new("notes.md")));
        assert!(is_text_extension(std::path::Path::new("main.rs")));
        assert!(!is_text_extension(std::path::Path::new("image.png")));
        assert!(!is_text_extension(std::path::Path::new("app.exe")));

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("pipit-content-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let text_file = dir.join("meeting.txt");
        let bin_file = dir.join("fake.log");
        fs::write(&text_file, "first line\nPipit rocks here\n").unwrap();
        fs::write(&bin_file, b"Pipit\0binary").unwrap();

        assert_eq!(
            find_in_file(&text_file, "pipit").map(|(line, _)| line),
            Some(2)
        );
        assert!(find_in_file(&bin_file, "pipit").is_none());

        let cancel = AtomicBool::new(false);
        let mut scanned = 0;
        let mut hits = Vec::new();
        let terms = vec!["pipit".to_owned()];
        search_directory(
            &dir,
            0,
            &terms,
            &cancel,
            &mut scanned,
            &mut hits,
            FULL_CONTENT_SEARCH_LIMITS,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "meeting.txt");
        assert_eq!(hits[0].line_number, 2);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn query_level_limits_bound_scanned_files_and_file_size() {
        const {
            assert!(
                QUERY_CONTENT_SEARCH_LIMITS.max_scanned_files
                    < FULL_CONTENT_SEARCH_LIMITS.max_scanned_files
            );
            assert!(
                QUERY_CONTENT_SEARCH_LIMITS.max_file_bytes
                    < FULL_CONTENT_SEARCH_LIMITS.max_file_bytes
            );
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pipit-content-limits-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        for index in 0..6 {
            fs::write(
                dir.join(format!("note-{index}.txt")),
                format!("Pipit note number {index}\n"),
            )
            .unwrap();
        }
        fs::write(dir.join("huge.txt"), format!("Pipit {}", "x".repeat(4096))).unwrap();

        let cancel = AtomicBool::new(false);
        let mut scanned = 0;
        let mut hits = Vec::new();
        let terms = vec!["pipit".to_owned()];
        let limits = ContentSearchLimits {
            max_scanned_files: 2,
            max_file_bytes: 1024,
        };
        search_directory(&dir, 0, &terms, &cancel, &mut scanned, &mut hits, limits);
        assert_eq!(scanned, 2, "scan must stop at the configured file budget");
        assert!(hits.len() <= 2);

        // A tiny file-size budget skips even matching files instead of reading them.
        let mut scanned = 0;
        let mut hits = Vec::new();
        search_directory(
            &dir,
            0,
            &terms,
            &cancel,
            &mut scanned,
            &mut hits,
            ContentSearchLimits {
                max_scanned_files: 10,
                max_file_bytes: 8,
            },
        );
        assert_eq!(scanned, 0);
        assert!(hits.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn content_matching_uses_the_same_name_rules() {
        let line = "Clash Verge 会记录微信视频的调试信息";
        assert!(line_matches(line, "cl"));
        assert!(line_matches(line, "ver"));
        assert!(line_matches(line, "cv"));
        assert!(!line_matches(line, "ch"));
        assert!(line_matches(line, "weixin"));
        assert!(line_matches(line, "wx"));
        assert!(line_matches(line, "shipin"));
        assert!(line_matches(line, "cl wx"));
        assert!(!line_matches(line, "cl zz"));
        assert!(line_matches("Clash Verge", "cv"));
        assert!(line_matches("profile_info settings", "pi"));
    }

    #[test]
    fn short_terms_do_not_match_arbitrary_positions_or_encoded_tokens() {
        assert!(!line_matches("mapping configuration", "pi"));
        assert!(!line_matches(
            "\"integrity\": \"sha512-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789\"",
            "pi"
        ));
        assert!(line_matches("Pipit rocks", "pi"));
        assert!(line_matches("pipeline configuration", "pi"));
        assert!(line_matches("api endpoint", "pi"));
    }

    #[test]
    fn best_content_matches_are_ranked_before_scan_order_is_truncated() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("pipit-content-rank-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a-noise.txt"), "mapping configuration\n").unwrap();
        fs::write(dir.join("z-pipit.txt"), "Pipit\n").unwrap();

        let cancel = AtomicBool::new(false);
        let mut scanned = 0;
        let mut hits = Vec::new();
        let terms = vec!["pi".to_owned()];
        search_directory(
            &dir,
            0,
            &terms,
            &cancel,
            &mut scanned,
            &mut hits,
            FULL_CONTENT_SEARCH_LIMITS,
        );
        hits.sort_by_key(|left| std::cmp::Reverse(left.score));

        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "z-pipit.txt");

        fs::remove_dir_all(&dir).unwrap();
    }
}
