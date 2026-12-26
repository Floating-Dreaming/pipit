use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use pipit_protocol::IconImage;

/// 上限与 frecency 一致量级；超出后淘汰最久未用的。
const MAX_ENTRIES: usize = 200;
/// 单条查询的最大字符数，避免异常长输入撑爆文件。
const MAX_QUERY_CHARS: usize = 200;
/// 低于这个长度不记录：单字符查询没有复用价值。
const MIN_QUERY_CHARS: usize = 2;
const MAX_META_LABEL_CHARS: usize = 24;
const MAX_ICON_CACHE: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HistoryMeta {
    pub kind_label: String,
    pub icon_kind: String,
    pub icon_text: String,
    pub accent: u8,
    pub group_label: String,
    pub target_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRecord {
    pub query: String,
    pub count: u32,
    pub last_used: u64,
    pub meta: Option<HistoryMeta>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Entry {
    count: u32,
    last_used: u64,
    meta: Option<HistoryMeta>,
}

/// 用户实际执行过的搜索词。
///
/// 只记录「回车执行过动作」的查询，不记录只输入没提交的，
/// 也不记录 `clip …` 前缀的剪贴板查询——避免把剪贴板内容写进磁盘。
#[derive(Debug, Default)]
pub struct SearchHistory {
    entries: BTreeMap<String, Entry>,
    path: Option<PathBuf>,
    icon_cache: RefCell<HashMap<String, Option<IconImage>>>,
}

impl SearchHistory {
    pub fn load() -> Self {
        let path = state_path();
        let entries = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self {
            entries,
            path,
            icon_cache: RefCell::new(HashMap::new()),
        }
    }

    /// 记录一次成功执行的查询。返回是否真的写入。
    #[cfg(test)]
    pub fn record(&mut self, query: &str) -> bool {
        self.record_with_meta(query, None)
    }

    pub fn record_with_meta(&mut self, query: &str, meta: Option<HistoryMeta>) -> bool {
        let Some(normalized) = normalize(query) else {
            return false;
        };
        let key = normalized;
        let entry = self.entries.entry(key.clone()).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used = entry.last_used.max(unix_seconds());
        if let Some(meta) = meta.and_then(sanitize_meta) {
            entry.meta = Some(meta);
            self.icon_cache.borrow_mut().remove(&key);
        }

        if self.entries.len() > MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(query, _)| query.clone());
            if let Some(query) = oldest {
                self.entries.remove(&query);
            }
        }
        self.persist();
        true
    }

    /// 最常用：按次数降序，同次数按最近使用降序。
    #[cfg(test)]
    pub fn most_used(&self, limit: usize) -> Vec<String> {
        self.most_used_entries(limit)
            .into_iter()
            .map(|record| record.query)
            .collect()
    }

    pub fn most_used_entries(&self, limit: usize) -> Vec<HistoryRecord> {
        let mut items = self
            .entries
            .iter()
            .map(|(query, entry)| (query.clone(), entry))
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .1
                .count
                .cmp(&left.1.count)
                .then(right.1.last_used.cmp(&left.1.last_used))
                .then(left.0.cmp(&right.0))
        });
        items
            .into_iter()
            .take(limit)
            .map(|(query, entry)| HistoryRecord {
                query,
                count: entry.count,
                last_used: entry.last_used,
                meta: entry.meta.clone(),
            })
            .collect()
    }

    /// 最近用过：按最后使用时间降序。
    #[cfg(test)]
    pub fn recent(&self, limit: usize) -> Vec<String> {
        self.recent_entries(limit)
            .into_iter()
            .map(|record| record.query)
            .collect()
    }

    pub fn recent_entries(&self, limit: usize) -> Vec<HistoryRecord> {
        let mut items = self
            .entries
            .iter()
            .map(|(query, entry)| (query.clone(), entry))
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .1
                .last_used
                .cmp(&left.1.last_used)
                .then(left.0.cmp(&right.0))
        });
        items
            .into_iter()
            .take(limit)
            .map(|(query, entry)| HistoryRecord {
                query,
                count: entry.count,
                last_used: entry.last_used,
                meta: entry.meta.clone(),
            })
            .collect()
    }

    pub fn icon_for_record(&self, record: &HistoryRecord) -> Option<IconImage> {
        let path = record.meta.as_ref()?.target_path.as_deref()?;
        let path_buf = std::path::Path::new(path);
        if !path_buf.is_absolute() {
            return None;
        }
        if let Some(cached) = self.icon_cache.borrow().get(&record.query) {
            return cached.clone();
        }
        let icon = crate::host::host()
            .load_or_extract_icon_raster(path_buf, fnv1a64(path))
            .filter(|icon| icon.width > 0 && icon.height > 0)
            .map(|icon| IconImage {
                width: icon.width,
                height: icon.height,
                rgba: Arc::from(icon.rgba),
            });
        if self.icon_cache.borrow().len() >= MAX_ICON_CACHE {
            self.icon_cache.borrow_mut().clear();
        }
        self.icon_cache
            .borrow_mut()
            .insert(record.query.clone(), icon.clone());
        icon
    }

    pub fn clear_icon_cache(&self) {
        let mut cache = self.icon_cache.borrow_mut();
        cache.clear();
        cache.shrink_to_fit();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.icon_cache.borrow_mut().clear();
        self.persist();
    }

    /// 删除一条已有的搜索记录；不存在或格式不合法时返回 false。
    pub fn remove(&mut self, query: &str) -> bool {
        let Some(normalized) = normalize(query) else {
            return false;
        };
        if self.entries.remove(&normalized).is_some() {
            self.icon_cache.borrow_mut().remove(&normalized);
            self.persist();
            true
        } else {
            false
        }
    }

    fn persist(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let text = serialize(&self.entries);
        let temp = path.with_extension("tmp");
        if fs::write(&temp, text).is_ok() {
            let _ = fs::remove_file(path);
            let _ = fs::rename(temp, path);
        }
    }
}

/// 规范化并过滤。不合格返回 `None`。
fn normalize(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.chars().count() < MIN_QUERY_CHARS || trimmed.chars().count() > MAX_QUERY_CHARS {
        return None;
    }
    let lower = trimmed.to_lowercase();
    // 剪贴板查询可能包含用户复制的内容，不落盘。
    if lower == "clip"
        || lower.starts_with("clip ")
        || lower.starts_with("clipboard")
        || lower.starts_with("剪贴板")
        || lower.starts_with("剪切板")
        || lower == "剪切"
        || lower.starts_with("剪切 ")
        || lower.starts_with("jqb ")
        || lower.starts_with("jtb ")
    {
        return None;
    }
    // 控制字符会破坏 TSV 格式。
    if trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn state_path() -> Option<PathBuf> {
    crate::host::host().search_history_file()
}

fn parse(text: &str) -> BTreeMap<String, Entry> {
    text.lines()
        .take(MAX_ENTRIES)
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let query = fields.next()?;
            let query = normalize(query)?;
            let count = fields.next()?.parse().ok()?;
            let last_used = fields.next()?.parse().ok()?;
            let kind_label = fields.next().unwrap_or("");
            let icon_kind = fields.next().unwrap_or("");
            let icon_text = fields.next().unwrap_or("");
            let accent = fields.next().and_then(|value| value.parse::<u8>().ok());
            let group_label = fields.next().unwrap_or("");
            let target_path = fields.next().filter(|value| !value.is_empty());
            let meta = if kind_label.is_empty() && icon_kind.is_empty() && icon_text.is_empty() {
                None
            } else {
                sanitize_meta(HistoryMeta {
                    kind_label: kind_label.to_owned(),
                    icon_kind: icon_kind.to_owned(),
                    icon_text: icon_text.to_owned(),
                    accent: accent.unwrap_or(0),
                    group_label: group_label.to_owned(),
                    target_path: target_path.map(str::to_owned),
                })
            };
            Some((
                query,
                Entry {
                    count,
                    last_used,
                    meta,
                },
            ))
        })
        .collect()
}

fn serialize(entries: &BTreeMap<String, Entry>) -> String {
    let mut output = String::new();
    for (query, entry) in entries {
        let meta = entry
            .meta
            .clone()
            .and_then(sanitize_meta)
            .unwrap_or_default();
        output.push_str(&format!(
            "{query}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            entry.count,
            entry.last_used,
            clean_field(&meta.kind_label, MAX_META_LABEL_CHARS),
            clean_field(&meta.icon_kind, MAX_META_LABEL_CHARS),
            clean_field(&meta.icon_text, 4),
            meta.accent.min(5),
            clean_field(&meta.group_label, MAX_META_LABEL_CHARS),
            meta.target_path
                .as_deref()
                .map(|path| clean_field(path, 512))
                .unwrap_or_default(),
        ));
    }
    output
}

fn sanitize_meta(meta: HistoryMeta) -> Option<HistoryMeta> {
    if meta.kind_label.trim().is_empty()
        && meta.icon_kind.trim().is_empty()
        && meta.icon_text.trim().is_empty()
    {
        return None;
    }
    let target_path = meta.target_path.filter(|path| {
        let trimmed = path.trim();
        trimmed.len() <= 512
            && !trimmed.chars().any(char::is_control)
            && std::path::Path::new(trimmed).is_absolute()
            && !trimmed.to_ascii_lowercase().starts_with("http")
    });
    Some(HistoryMeta {
        kind_label: clean_field(&meta.kind_label, MAX_META_LABEL_CHARS),
        icon_kind: clean_field(&meta.icon_kind, MAX_META_LABEL_CHARS),
        icon_text: clean_field(&meta.icon_text, 4),
        accent: meta.accent.min(5),
        group_label: clean_field(&meta.group_label, MAX_META_LABEL_CHARS),
        target_path: target_path.map(|path| clean_field(&path, 512)),
    })
}

fn clean_field(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|character| !character.is_control() && *character != '\t')
        .take(max_chars)
        .collect()
}

fn fnv1a64(value: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::{SearchHistory, normalize, parse, serialize};

    fn history_with(entries: &[(&str, u32, u64)]) -> SearchHistory {
        let mut history = SearchHistory::default();
        for (query, count, last_used) in entries {
            history.entries.insert(
                (*query).to_owned(),
                super::Entry {
                    count: *count,
                    last_used: *last_used,
                    meta: None,
                },
            );
        }
        history
    }

    #[test]
    fn most_used_ranks_by_count_then_recency() {
        let history = history_with(&[("pi", 5, 100), ("base64", 9, 90), ("wx", 5, 200)]);
        assert_eq!(history.most_used(3), vec!["base64", "wx", "pi"]);
        assert_eq!(history.most_used(1), vec!["base64"]);
    }

    #[test]
    fn recent_ranks_by_last_used() {
        let history = history_with(&[("pi", 5, 100), ("base64", 9, 90), ("wx", 5, 200)]);
        assert_eq!(history.recent(3), vec!["wx", "pi", "base64"]);
    }

    #[test]
    fn rejects_short_long_clipboard_and_control_queries() {
        assert_eq!(normalize("pi"), Some("pi".to_owned()));
        assert_eq!(normalize("  base64  "), Some("base64".to_owned()));
        assert_eq!(normalize("a"), None);
        assert_eq!(normalize(""), None);
        assert_eq!(normalize("clip"), None);
        assert_eq!(normalize("clip 密码"), None);
        assert_eq!(normalize("clipboard persist"), None);
        assert_eq!(normalize("剪贴板 记录"), None);
        assert_eq!(normalize("a\tb"), None);
        assert_eq!(normalize(&"x".repeat(201)), None);
    }

    #[test]
    fn record_increments_and_normalizes() {
        let mut history = SearchHistory::default();
        assert!(history.record("  Pi  "));
        assert!(history.record("Pi"));
        assert!(!history.record("clip secret"));
        assert!(!history.record("a"));
        let entry = history.entries.get("Pi").unwrap();
        assert_eq!(entry.count, 2);
    }

    #[test]
    fn round_trips_and_ignores_malformed_lines() {
        let mut history = SearchHistory::default();
        history.record("pi");
        let text = serialize(&history.entries);
        let parsed = parse(&format!("{text}broken\nnope\tnot-a-number\t2\n"));
        assert_eq!(parsed.get("pi").unwrap().count, 1);
        assert_eq!(parsed.len(), 1);
    }

    #[test]
    fn evicts_oldest_when_over_capacity() {
        let mut history = SearchHistory::default();
        for index in 0..super::MAX_ENTRIES + 5 {
            let query = format!("q{index}");
            history.entries.insert(
                query,
                super::Entry {
                    count: 1,
                    last_used: index as u64,
                    meta: None,
                },
            );
        }
        let before = history.entries.len();
        history.record("fresh");
        assert!(history.entries.len() <= before);
        assert!(history.entries.contains_key("fresh"));
        assert!(!history.entries.contains_key("q0"));
    }

    #[test]
    fn clear_empties_history() {
        let mut history = SearchHistory::default();
        history.record("pi");
        assert!(!history.entries.is_empty());
        history.clear();
        assert!(history.entries.is_empty());
        assert!(history.most_used(5).is_empty());
    }

    #[test]
    fn remove_deletes_only_the_selected_query() {
        let mut history = history_with(&[("pi", 1, 100), ("base64", 1, 200), ("wx", 1, 300)]);

        assert!(history.remove("base64"));
        assert!(!history.remove("base64"));
        assert_eq!(history.recent(10), vec!["wx", "pi"]);
        assert_eq!(history.most_used(10), vec!["wx", "pi"]);
    }

    #[test]
    fn round_trips_history_metadata_and_accepts_legacy_rows() {
        let local_path = if cfg!(windows) {
            r"C:\docs\report.pdf"
        } else {
            "/docs/report.pdf"
        };
        let mut history = SearchHistory::default();
        assert!(history.record_with_meta(
            "report",
            Some(super::HistoryMeta {
                kind_label: "文件".into(),
                icon_kind: "file".into(),
                icon_text: "报".into(),
                accent: 3,
                group_label: "文件".into(),
                target_path: Some(local_path.into()),
            }),
        ));

        let text = serialize(&history.entries);
        let line = text.lines().next().unwrap();
        assert_eq!(line.split('\t').count(), 9);

        let parsed = parse(&text);
        let entry = parsed.get("report").unwrap();
        assert_eq!(entry.count, 1);
        let meta = entry.meta.as_ref().unwrap();
        assert_eq!(meta.kind_label, "文件");
        assert_eq!(meta.icon_kind, "file");
        assert_eq!(meta.icon_text, "报");
        assert_eq!(meta.accent, 3);
        assert_eq!(meta.group_label, "文件");
        assert_eq!(meta.target_path.as_deref(), Some(local_path));

        let legacy = parse("pi\t4\t1700000000\n");
        let old = legacy.get("pi").unwrap();
        assert_eq!(old.count, 4);
        assert_eq!(old.meta, None);
    }

    #[test]
    fn metadata_is_sanitized_and_paths_must_be_local_and_absolute() {
        let local_path = if cfg!(windows) {
            r"C:\ok\site.html"
        } else {
            "/ok/site.html"
        };
        let mut history = SearchHistory::default();
        assert!(history.record_with_meta(
            "doc",
            Some(super::HistoryMeta {
                kind_label: "文\n件\t".into(),
                icon_kind: "file".into(),
                icon_text: "很长的图标文字".into(),
                accent: 9,
                group_label: "文件".into(),
                target_path: Some("relative/path.txt".into()),
            }),
        ));
        let meta = history.entries.get("doc").unwrap().meta.clone().unwrap();
        assert_eq!(meta.kind_label, "文件");
        assert_eq!(meta.icon_text.chars().count(), 4);
        assert_eq!(meta.accent, 5);
        assert_eq!(meta.target_path, None);

        let mut local_path_history = SearchHistory::default();
        assert!(local_path_history.record_with_meta(
            "site",
            Some(super::HistoryMeta {
                kind_label: "网页".into(),
                icon_kind: "web".into(),
                icon_text: "网".into(),
                accent: 0,
                group_label: "网页".into(),
                target_path: Some(local_path.into()),
            }),
        ));
        assert_eq!(
            local_path_history
                .entries
                .get("site")
                .unwrap()
                .meta
                .as_ref()
                .unwrap()
                .target_path
                .as_deref(),
            Some(local_path)
        );

        let mut missing_meta = SearchHistory::default();
        assert!(missing_meta.record_with_meta("plain", Some(super::HistoryMeta::default())));
        assert_eq!(missing_meta.entries.get("plain").unwrap().meta, None);
    }

    #[test]
    fn clipboard_content_queries_are_never_persisted() {
        for query in [
            "clip",
            "clip 密码",
            "clipboard persist",
            "剪贴板 记录",
            "剪切板 记录",
            "剪切",
            "剪切 密码",
            "jqb 密码",
            "jtb 密码",
        ] {
            assert_eq!(normalize(query), None, "{query:?} must be rejected");
        }
    }
}
