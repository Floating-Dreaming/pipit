use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use pipit_catalog::SearchText;

use crate::file_index;

const MAX_DEPTH: usize = 5;
const MAX_SCANNED_FILES: usize = 1_500;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_HITS: usize = 50;
const MAX_SNIPPET_CHARS: usize = 96;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentMatch {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub line_number: usize,
    pub snippet: String,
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
    let needle = needle.trim();
    if needle.chars().count() < 2 {
        return Vec::new();
    }
    let needle_lower = needle.to_lowercase();
    let mut hits = Vec::new();
    let mut scanned_files = 0usize;
    for root in file_index::search_roots() {
        search_directory(
            &root,
            0,
            &needle_lower,
            cancelled,
            &mut scanned_files,
            &mut hits,
        );
        if cancelled.load(Ordering::Relaxed)
            || hits.len() >= MAX_HITS
            || scanned_files >= MAX_SCANNED_FILES
        {
            break;
        }
    }
    hits
}

fn search_directory(
    dir: &Path,
    depth: usize,
    needle_lower: &str,
    cancelled: &AtomicBool,
    scanned_files: &mut usize,
    hits: &mut Vec<ContentMatch>,
) {
    if depth > MAX_DEPTH
        || cancelled.load(Ordering::Relaxed)
        || hits.len() >= MAX_HITS
        || *scanned_files >= MAX_SCANNED_FILES
    {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.take(500).flatten() {
        if cancelled.load(Ordering::Relaxed)
            || hits.len() >= MAX_HITS
            || *scanned_files >= MAX_SCANNED_FILES
        {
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
                needle_lower,
                cancelled,
                scanned_files,
                hits,
            );
            continue;
        }
        if !file_type.is_file() || !is_text_extension(&path) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.len() == 0 || metadata.len() > MAX_FILE_BYTES {
            continue;
        }
        *scanned_files += 1;
        if let Some((line_number, snippet)) = find_in_file(&path, needle_lower) {
            let display_name = path.file_name().map_or_else(
                || name_lossy.into_owned(),
                |v| v.to_string_lossy().into_owned(),
            );
            let id = (1_u64 << 62) | fnv1a64(path.to_string_lossy().to_lowercase().as_bytes());
            hits.push(ContentMatch {
                id,
                name: display_name,
                path,
                line_number,
                snippet,
            });
        }
    }
}

fn find_in_file(path: &Path, needle_lower: &str) -> Option<(usize, String)> {
    let bytes = fs::read(path).ok()?;
    if bytes.iter().take(4_096).any(|b| *b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    for (index, line) in text.lines().enumerate() {
        if line_matches(line, needle_lower) {
            let compact = line.split_whitespace().collect::<Vec<_>>().join(" ");
            let snippet = if compact.chars().count() > MAX_SNIPPET_CHARS {
                let mut truncated = compact
                    .chars()
                    .take(MAX_SNIPPET_CHARS - 1)
                    .collect::<String>();
                truncated.push('…');
                truncated
            } else {
                compact
            };
            return Some((index + 1, snippet));
        }
    }
    None
}

fn line_matches(line: &str, needle: &str) -> bool {
    let terms = needle
        .split_whitespace()
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    if terms.is_empty() {
        return false;
    }
    let lower = line.to_lowercase();
    let mut indexed = None;
    for term in terms {
        if lower.contains(term) {
            continue;
        }
        let search = indexed.get_or_insert_with(|| SearchText::from_text(line));
        if !search.matches_term(term) {
            return false;
        }
    }
    true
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
        find_in_file, is_text_extension, line_matches, parse_content_query, search_directory,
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
        search_directory(&dir, 0, "pipit", &cancel, &mut scanned, &mut hits);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "meeting.txt");
        assert_eq!(hits[0].line_number, 2);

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
    }
}
