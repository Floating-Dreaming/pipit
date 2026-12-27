use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_ENTRIES: usize = 500;
/// Minimum interval between disk writes triggered by [`Frecency::record`].
/// Within this window records only mark the state dirty; [`Frecency::flush`],
/// [`Frecency::clear`], and `Drop` write pending changes.
const PERSIST_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    count: u32,
    last_used: u64,
}

#[derive(Debug, Default)]
pub struct Frecency {
    entries: BTreeMap<u64, Entry>,
    path: Option<PathBuf>,
    dirty: bool,
    last_persist: Option<Instant>,
}

impl Frecency {
    pub fn load_from(path: Option<PathBuf>) -> Self {
        let entries = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self {
            entries,
            path,
            dirty: false,
            last_persist: None,
        }
    }

    pub fn record(&mut self, id: u64) {
        if id >= u64::MAX - 4_096 {
            return;
        }
        self.record_at(id, unix_seconds());
        self.dirty = true;
        self.flush_if_due();
    }

    /// Writes pending changes to disk if any. Safe to call on shutdown or
    /// before hiding; `Drop` calls it automatically.
    pub fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        self.last_persist = Some(Instant::now());
        self.dirty = !self.persist();
    }

    fn flush_if_due(&mut self) {
        let due = self
            .last_persist
            .is_none_or(|last| last.elapsed() >= PERSIST_INTERVAL);
        if due {
            self.flush();
        }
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

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dirty = true;
        self.flush();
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

    /// Returns whether the state was written (or there is no path to write).
    fn persist(&self) -> bool {
        let Some(path) = &self.path else {
            return true;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let text = serialize(&self.entries);
        let temp = path.with_extension("tmp");
        if fs::write(&temp, text).is_err() {
            return false;
        }
        let _ = fs::remove_file(path);
        fs::rename(&temp, path).is_ok()
    }
}

impl Drop for Frecency {
    fn drop(&mut self) {
        self.flush();
    }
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
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::{Frecency, parse, serialize};

    fn temp_file(name: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "pipit-frecency-{}-{name}-{}.tsv",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn persisted_count(path: &Path) -> Option<String> {
        fs::read_to_string(path)
            .ok()?
            .lines()
            .next()?
            .split('\t')
            .nth(1)
            .map(str::to_owned)
    }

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

    #[test]
    fn record_writes_immediately_then_defers_within_the_interval() {
        let path = temp_file("defer");
        let _ = fs::remove_file(&path);
        let mut frecency = Frecency::load_from(Some(path.clone()));

        frecency.record(5);
        let first = fs::read_to_string(&path).expect("first record writes immediately");
        assert_eq!(persisted_count(&path).as_deref(), Some("1"));

        frecency.record(5);
        let deferred = fs::read_to_string(&path).unwrap();
        assert_eq!(
            deferred, first,
            "a record inside the flush interval must not rewrite the file"
        );
        assert!(frecency.dirty);

        frecency.flush();
        assert!(!frecency.dirty);
        assert_eq!(persisted_count(&path).as_deref(), Some("2"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn drop_flushes_pending_changes() {
        let path = temp_file("drop");
        let _ = fs::remove_file(&path);
        {
            let mut frecency = Frecency::load_from(Some(path.clone()));
            frecency.record(7);
            frecency.record(7);
            assert!(frecency.dirty);
        }
        assert_eq!(
            persisted_count(&path).as_deref(),
            Some("2"),
            "dropping the store must write deferred changes"
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn clear_persists_immediately_and_survives_reload() {
        let path = temp_file("clear");
        let _ = fs::remove_file(&path);
        let mut frecency = Frecency::load_from(Some(path.clone()));
        frecency.record(9);
        assert!(frecency.has(9));

        frecency.clear();
        assert!(!frecency.has(9));
        assert!(!frecency.dirty);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.is_empty(), "cleared state must be written: {text:?}");
        assert!(Frecency::load_from(Some(path.clone())).entries.is_empty());
        let _ = fs::remove_file(&path);
    }
}
