use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// 上限与 frecency 一致量级；超出后淘汰最久未用的。
const MAX_ENTRIES: usize = 200;
/// 单条查询的最大字符数，避免异常长输入撑爆文件。
const MAX_QUERY_CHARS: usize = 200;
/// 低于这个长度不记录：单字符查询没有复用价值。
const MIN_QUERY_CHARS: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    count: u32,
    last_used: u64,
}

/// 用户实际执行过的搜索词。
///
/// 只记录「回车执行过动作」的查询，不记录只输入没提交的，
/// 也不记录 `clip …` 前缀的剪贴板查询——避免把剪贴板内容写进磁盘。
#[derive(Debug, Default)]
pub struct SearchHistory {
    entries: BTreeMap<String, Entry>,
    path: Option<PathBuf>,
}

impl SearchHistory {
    pub fn load() -> Self {
        let path = state_path();
        let entries = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self { entries, path }
    }

    /// 记录一次成功执行的查询。返回是否真的写入。
    pub fn record(&mut self, query: &str) -> bool {
        let Some(normalized) = normalize(query) else {
            return false;
        };
        let entry = self.entries.entry(normalized).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used = entry.last_used.max(unix_seconds());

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
    pub fn most_used(&self, limit: usize) -> Vec<String> {
        let mut items = self
            .entries
            .iter()
            .map(|(query, entry)| (query.clone(), entry.count, entry.last_used))
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .1
                .cmp(&left.1)
                .then(right.2.cmp(&left.2))
                .then(left.0.cmp(&right.0))
        });
        items
            .into_iter()
            .take(limit)
            .map(|(query, _, _)| query)
            .collect()
    }

    /// 最近用过：按最后使用时间降序。
    pub fn recent(&self, limit: usize) -> Vec<String> {
        let mut items = self
            .entries
            .iter()
            .map(|(query, entry)| (query.clone(), entry.last_used))
            .collect::<Vec<_>>();
        items.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
        items
            .into_iter()
            .take(limit)
            .map(|(query, _)| query)
            .collect()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.persist();
    }

    /// 删除一条已有的搜索记录；不存在或格式不合法时返回 false。
    pub fn remove(&mut self, query: &str) -> bool {
        let Some(normalized) = normalize(query) else {
            return false;
        };
        if self.entries.remove(&normalized).is_some() {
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
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("Pipit").join("search-history.tsv"))
}

fn parse(text: &str) -> BTreeMap<String, Entry> {
    text.lines()
        .take(MAX_ENTRIES)
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let query = fields.next()?;
            let count = fields.next()?.parse().ok()?;
            let last_used = fields.next()?.parse().ok()?;
            Some((query.to_owned(), Entry { count, last_used }))
        })
        .collect()
}

fn serialize(entries: &BTreeMap<String, Entry>) -> String {
    let mut output = String::new();
    for (query, entry) in entries {
        output.push_str(&format!("{query}\t{}\t{}\n", entry.count, entry.last_used));
    }
    output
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
}
