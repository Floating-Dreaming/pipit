use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_ENTRIES: usize = 500;

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    count: u32,
    last_used: u64,
}

#[derive(Debug, Default)]
pub struct Frecency {
    entries: BTreeMap<u64, Entry>,
    path: Option<PathBuf>,
}

impl Frecency {
    pub fn load() -> Self {
        Self::load_from(state_path())
    }

    pub fn load_from(path: Option<PathBuf>) -> Self {
        let entries = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self { entries, path }
    }

    pub fn record(&mut self, id: u64) {
        if id >= u64::MAX - 4_096 {
            return;
        }
        self.record_at(id, unix_seconds());
        self.persist();
    }

    pub fn score(&self, id: u64) -> i64 {
        let Some(entry) = self.entries.get(&id) else {
            return 0;
        };
        let age = unix_seconds().saturating_sub(entry.last_used);
        let recency_weight = if age < 86_400 {
            4.0
        } else if age < 7 * 86_400 {
            2.0
        } else if age < 30 * 86_400 {
            1.0
        } else {
            0.25
        };
        ((1.0 + f64::from(entry.count)).ln() * recency_weight * 100.0).round() as i64
    }

    pub fn search_boost(&self, id: u64) -> i32 {
        self.score(id).clamp(0, 45) as i32
    }

    pub fn has(&self, id: u64) -> bool {
        self.entries.contains_key(&id)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.persist();
    }

    fn record_at(&mut self, id: u64, timestamp: u64) {
        if id >= u64::MAX - 4_096 {
            return;
        }
        let entry = self.entries.entry(id).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used = entry.last_used.max(timestamp);

        if self.entries.len() > MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, _)| *id);
            if let Some(id) = oldest {
                self.entries.remove(&id);
            }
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

pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support/Pipit"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("Pipit"))
    }
}

fn state_path() -> Option<PathBuf> {
    data_dir().map(|base| base.join("frecency.tsv"))
}

fn parse(text: &str) -> BTreeMap<u64, Entry> {
    text.lines()
        .take(MAX_ENTRIES)
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let id = fields.next()?.parse().ok()?;
            let count = fields.next()?.parse().ok()?;
            let last_used = fields.next()?.parse().ok()?;
            Some((id, Entry { count, last_used }))
        })
        .collect()
}

fn serialize(entries: &BTreeMap<u64, Entry>) -> String {
    let mut output = String::new();
    for (id, entry) in entries {
        output.push_str(&format!("{id}\t{}\t{}\n", entry.count, entry.last_used));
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
    use super::{Frecency, parse, serialize};

    #[test]
    fn round_trips_and_ignores_malformed_lines() {
        let mut frecency = Frecency::default();
        frecency.record_at(42, 100);
        frecency.record_at(42, 120);

        let text = serialize(&frecency.entries);
        let parsed = parse(&format!("{text}broken\n7\tnot-a-number\t2\n"));

        assert_eq!(parsed.get(&42).unwrap().count, 2);
        assert_eq!(parsed.get(&42).unwrap().last_used, 120);
        assert_eq!(parsed.len(), 1);
    }

    #[test]
    fn dynamic_results_are_never_persisted() {
        let mut frecency = Frecency::default();
        frecency.record_at(u64::MAX - 1, 100);
        assert!(frecency.entries.is_empty());
    }

    #[test]
    fn repeated_use_increases_the_empty_query_score() {
        let mut frecency = Frecency::default();
        frecency.record_at(5, 100);
        let once = frecency.score(5);
        frecency.record_at(5, 120);
        assert!(frecency.score(5) >= once);
        assert!(frecency.score(999) == 0);
    }

    #[test]
    fn clear_removes_all_recorded_entries() {
        let mut frecency = Frecency::default();
        frecency.record_at(5, 100);
        assert!(frecency.has(5));
        frecency.clear();
        assert!(!frecency.has(5));
        assert_eq!(frecency.score(5), 0);
    }
}
