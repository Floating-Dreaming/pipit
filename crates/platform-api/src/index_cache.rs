//! Bounded on-disk cache for index-like startup data (installed apps and the
//! common-file index).
//!
//! The cache is deliberately small and short-lived: each file has a hard byte
//! cap, an expiry (TTL), a format version, and an invalidation key derived from
//! the user profile and scan roots. Corrupt, expired, oversized, or foreign
//! files are discarded silently so callers always fall back to a fresh scan.
//! Only display metadata already visible in the launcher (names, paths,
//! groups) is stored; no file contents or user settings are persisted here.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// On-disk format version. Bump when the layout or field meaning changes.
pub const FORMAT_VERSION: u32 = 1;
/// Invalidation-key schema version. Bump when the hashed inputs change.
pub const KEY_SCHEMA_VERSION: u32 = 1;
/// Cached app scans are reused for at most 12 hours.
pub const APPS_TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Cached common-file scans are reused for at most 6 hours.
pub const FILES_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// Hard cap for the serialized app index cache file (256 KiB).
pub const MAX_APPS_BYTES: usize = 256 * 1024;
/// Hard cap for the serialized common-file index cache file (512 KiB).
pub const MAX_FILES_BYTES: usize = 512 * 1024;
/// Hard cap for the whole index cache directory (apps + files + temps).
pub const MAX_TOTAL_BYTES: usize = MAX_APPS_BYTES + MAX_FILES_BYTES;

const APPS_MAX_ENTRIES: usize = 4_096;
const FILES_MAX_ENTRIES: usize = 8_192;
const FUTURE_SKEW_SECS: u64 = 300;
const HEADER_MAGIC: &str = "PIPIT-INDEX-CACHE";
const APPS_FILE: &str = "apps.tsv";
const FILES_FILE: &str = "files.tsv";
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One cached installed-app entry. `key` is the platform scan key (`app-<hex>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedApp {
    pub key: String,
    pub name: String,
    pub path: String,
    pub group: String,
}

/// One cached file-index entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedFile {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub group: String,
    pub is_directory: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Apps,
    Files,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Files => "files",
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Apps => APPS_FILE,
            Self::Files => FILES_FILE,
        }
    }

    fn ttl(self) -> Duration {
        match self {
            Self::Apps => APPS_TTL,
            Self::Files => FILES_TTL,
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Apps => MAX_APPS_BYTES,
            Self::Files => MAX_FILES_BYTES,
        }
    }

    fn max_entries(self) -> usize {
        match self {
            Self::Apps => APPS_MAX_ENTRIES,
            Self::Files => FILES_MAX_ENTRIES,
        }
    }
}

/// Handle to the index cache directory (`<cache_dir>/index`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexCache {
    dir: PathBuf,
}

impl IndexCache {
    pub fn new(cache_root: &Path) -> Self {
        Self {
            dir: cache_root.join("index"),
        }
    }

    /// Cache rooted at the current platform's cache directory, if resolvable.
    pub fn current() -> Option<Self> {
        crate::paths::current().map(|paths| Self::new(paths.cache_dir()))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Loads the cached app snapshot when it is fresh and matches `key`.
    pub fn load_apps(&self, key: &str, now: SystemTime) -> Option<Vec<CachedApp>> {
        self.load_snapshot(Kind::Apps, key, now, parse_app_record)
    }

    /// Stores an app snapshot atomically, truncating trailing entries to fit
    /// the hard byte cap.
    pub fn store_apps(&self, key: &str, apps: &[CachedApp], now: SystemTime) -> Result<(), String> {
        validate_key(key)?;
        let records = apps
            .iter()
            .take(Kind::Apps.max_entries())
            .map(|app| {
                format!(
                    "{}\t{}\t{}\t{}",
                    escape_field(&app.key),
                    escape_field(&app.name),
                    escape_field(&app.path),
                    escape_field(&app.group)
                )
            })
            .collect::<Vec<_>>();
        self.store_snapshot(Kind::Apps, key, now, records)
    }

    /// Loads the cached common-file snapshot when it is fresh and matches `key`.
    pub fn load_files(&self, key: &str, now: SystemTime) -> Option<Vec<CachedFile>> {
        self.load_snapshot(Kind::Files, key, now, parse_file_record)
    }

    /// Stores a common-file snapshot atomically, truncating trailing entries
    /// to fit the hard byte cap.
    pub fn store_files(
        &self,
        key: &str,
        files: &[CachedFile],
        now: SystemTime,
    ) -> Result<(), String> {
        validate_key(key)?;
        let records = files
            .iter()
            .take(Kind::Files.max_entries())
            .map(|file| {
                format!(
                    "{:016x}\t{}\t{}\t{}\t{}",
                    file.id,
                    escape_field(&file.name),
                    escape_field(&file.path),
                    escape_field(&file.group),
                    if file.is_directory { '1' } else { '0' }
                )
            })
            .collect::<Vec<_>>();
        self.store_snapshot(Kind::Files, key, now, records)
    }

    fn load_snapshot<T>(
        &self,
        kind: Kind,
        key: &str,
        now: SystemTime,
        parse_record: impl Fn(&str) -> Option<T>,
    ) -> Option<Vec<T>> {
        if validate_key(key).is_err() {
            return None;
        }
        let path = self.dir.join(kind.file_name());
        let parsed = read_snapshot(kind, key, now, &path, &parse_record);
        if parsed.is_none() {
            remove_regular_file(&path);
        }
        parsed
    }

    fn store_snapshot(
        &self,
        kind: Kind,
        key: &str,
        now: SystemTime,
        records: Vec<String>,
    ) -> Result<(), String> {
        let created_at = now
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "system clock is before UNIX epoch".to_owned())?
            .as_secs();
        let content = encode_snapshot(kind, key, created_at, records, kind.max_bytes());
        fs::create_dir_all(&self.dir)
            .map_err(|error| format!("unable to create index cache dir: {error}"))?;
        evict_unknown_entries(&self.dir);

        let nanos = now
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let temp = self.dir.join(format!(
            ".tmp-{}-{}-{nanos}",
            kind.name(),
            std::process::id()
        ));
        let result = (|| -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            drop(file);
            let target = self.dir.join(kind.file_name());
            match fs::rename(&temp, &target) {
                Ok(()) => Ok(()),
                Err(_) => {
                    let _ = fs::remove_file(&target);
                    fs::rename(&temp, &target)
                }
            }
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result.map_err(|error| format!("unable to write index cache: {error}"))
    }
}

/// Builds the cache invalidation key from the user's home directory, the
/// relevant scan roots, the scan limit, and the key schema version. The key
/// changes whenever any of those change, so a moved profile, edited folder
/// list, or changed scan limit misses the cache instead of showing stale data.
pub fn invalidation_key(home: Option<&Path>, roots: &[PathBuf], scan_limit: usize) -> String {
    let mut hash = FNV_OFFSET_BASIS;
    feed(&mut hash, &KEY_SCHEMA_VERSION.to_le_bytes());
    match home {
        Some(home) => {
            feed(&mut hash, &[1]);
            feed(&mut hash, normalize_path(home).as_bytes());
            feed(&mut hash, &[0]);
        }
        None => feed(&mut hash, &[0]),
    }
    let mut normalized = roots
        .iter()
        .map(|root| normalize_path(root))
        .collect::<Vec<_>>();
    normalized.sort();
    normalized.dedup();
    feed(&mut hash, &(normalized.len() as u64).to_le_bytes());
    for root in normalized {
        feed(&mut hash, root.as_bytes());
        feed(&mut hash, &[0]);
    }
    feed(&mut hash, &(scan_limit as u64).to_le_bytes());
    format!("{hash:016x}")
}

fn normalize_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut normalized = raw.replace('\\', "/");
    if cfg!(windows) {
        normalized = normalized.to_lowercase();
    }
    normalized
}

fn feed(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

fn validate_key(key: &str) -> Result<(), String> {
    if !key.is_empty()
        && key.len() <= 128
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        Ok(())
    } else {
        Err("invalid index cache key".to_owned())
    }
}

fn build_header(kind: Kind, key: &str, created_at: u64, count: usize) -> String {
    format!(
        "{HEADER_MAGIC}\t{FORMAT_VERSION}\nkind\t{}\ncreated_at\t{created_at}\nkey\t{key}\ncount\t{count}\n",
        kind.name()
    )
}

fn encode_snapshot(
    kind: Kind,
    key: &str,
    created_at: u64,
    records: Vec<String>,
    max_bytes: usize,
) -> String {
    let mut body = String::new();
    let mut kept = 0usize;
    for record in records {
        let next = kept + 1;
        let projected =
            build_header(kind, key, created_at, next).len() + body.len() + record.len() + 1;
        if projected > max_bytes {
            break;
        }
        body.push_str(&record);
        body.push('\n');
        kept = next;
    }
    let mut output = build_header(kind, key, created_at, kept);
    output.push_str(&body);
    output
}

fn read_snapshot<T>(
    kind: Kind,
    expected_key: &str,
    now: SystemTime,
    path: &Path,
    parse_record: &impl Fn(&str) -> Option<T>,
) -> Option<Vec<T>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_file() || metadata.len() > kind.max_bytes() as u64 {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take((kind.max_bytes() + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > kind.max_bytes() {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let mut lines = text.lines();

    let (magic, version) = lines.next()?.split_once('\t')?;
    if magic != HEADER_MAGIC || version.parse::<u32>().ok()? != FORMAT_VERSION {
        return None;
    }
    if lines.next()?.strip_prefix("kind\t")? != kind.name() {
        return None;
    }
    let created_at = lines
        .next()?
        .strip_prefix("created_at\t")?
        .parse::<u64>()
        .ok()?;
    if lines.next()?.strip_prefix("key\t")? != expected_key {
        return None;
    }
    let count = lines
        .next()?
        .strip_prefix("count\t")?
        .parse::<usize>()
        .ok()?;
    if count > kind.max_entries() {
        return None;
    }

    let now_secs = now.duration_since(UNIX_EPOCH).ok()?.as_secs();
    if created_at > now_secs && created_at - now_secs > FUTURE_SKEW_SECS {
        return None;
    }
    if now_secs.saturating_sub(created_at) >= kind.ttl().as_secs() {
        return None;
    }

    let mut records = Vec::with_capacity(count);
    for line in lines {
        if records.len() >= count {
            return None;
        }
        records.push(parse_record(line)?);
    }
    if records.len() != count {
        return None;
    }
    Some(records)
}

fn parse_app_record(line: &str) -> Option<CachedApp> {
    let mut fields = line.split('\t');
    let key = unescape_field(fields.next()?)?;
    let name = unescape_field(fields.next()?)?;
    let path = unescape_field(fields.next()?)?;
    let group = unescape_field(fields.next()?)?;
    if fields.next().is_some() {
        return None;
    }
    if key.is_empty() || name.is_empty() || path.is_empty() || group.is_empty() {
        return None;
    }
    Some(CachedApp {
        key,
        name,
        path,
        group,
    })
}

fn parse_file_record(line: &str) -> Option<CachedFile> {
    let mut fields = line.split('\t');
    let id = u64::from_str_radix(fields.next()?, 16).ok()?;
    let name = unescape_field(fields.next()?)?;
    let path = unescape_field(fields.next()?)?;
    let group = unescape_field(fields.next()?)?;
    let is_directory = match fields.next()? {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    if fields.next().is_some() {
        return None;
    }
    if id == 0 || name.is_empty() || path.is_empty() || group.is_empty() {
        return None;
    }
    Some(CachedFile {
        id,
        name,
        path,
        group,
        is_directory,
    })
}

fn escape_field(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => output.push_str("\\\\"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            other => output.push(other),
        }
    }
    output
}

fn unescape_field(value: &str) -> Option<String> {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\0' {
            return None;
        }
        if ch != '\\' {
            output.push(ch);
            continue;
        }
        match chars.next()? {
            '\\' => output.push('\\'),
            't' => output.push('\t'),
            'n' => output.push('\n'),
            'r' => output.push('\r'),
            _ => return None,
        }
    }
    Some(output)
}

fn remove_regular_file(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.file_type().is_file() {
        let _ = fs::remove_file(path);
    }
}

/// Removes stale or foreign entries from the index cache directory so the
/// directory never grows past the known cache files (and their size caps).
fn evict_unknown_entries(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == APPS_FILE || name == FILES_FILE {
            continue;
        }
        if let Ok(metadata) = fs::symlink_metadata(entry.path())
            && metadata.file_type().is_file()
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        APPS_TTL, CachedApp, CachedFile, FILES_TTL, FORMAT_VERSION, IndexCache, MAX_APPS_BYTES,
        MAX_FILES_BYTES, MAX_TOTAL_BYTES, invalidation_key,
    };
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "pipit-index-cache-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn base_now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_700_000_000)
    }

    fn sample_apps() -> Vec<CachedApp> {
        vec![
            CachedApp {
                key: "app-1a2b".to_owned(),
                name: "记事本".to_owned(),
                path: "C:\\Windows\\notepad.exe".to_owned(),
                group: "应用".to_owned(),
            },
            CachedApp {
                key: "app-3c4d".to_owned(),
                name: "Terminal".to_owned(),
                path: "/Applications/Terminal.app".to_owned(),
                group: "Utilities".to_owned(),
            },
        ]
    }

    fn sample_files() -> Vec<CachedFile> {
        vec![
            CachedFile {
                id: (1_u64 << 63) | 42,
                name: "报告".to_owned(),
                path: "C:\\Users\\demo\\Documents\\报告.docx".to_owned(),
                group: "Documents".to_owned(),
                is_directory: false,
            },
            CachedFile {
                id: (1_u64 << 63) | 99,
                name: "Projects".to_owned(),
                path: "C:\\Users\\demo\\Projects".to_owned(),
                group: "Desktop".to_owned(),
                is_directory: true,
            },
        ]
    }

    fn dir_total_bytes(dir: &Path) -> u64 {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    }

    #[test]
    fn round_trips_apps_and_files_within_caps() {
        let root = temp_root("roundtrip");
        let cache = IndexCache::new(&root);
        let now = base_now();
        cache.store_apps("key-a", &sample_apps(), now).unwrap();
        cache.store_files("key-f", &sample_files(), now).unwrap();

        assert_eq!(cache.load_apps("key-a", now).unwrap(), sample_apps());
        assert_eq!(cache.load_files("key-f", now).unwrap(), sample_files());
        assert!(cache.dir().join("apps.tsv").metadata().unwrap().len() <= MAX_APPS_BYTES as u64);
        assert!(cache.dir().join("files.tsv").metadata().unwrap().len() <= MAX_FILES_BYTES as u64);
        assert!(dir_total_bytes(cache.dir()) <= MAX_TOTAL_BYTES as u64);
        let header = fs::read_to_string(cache.dir().join("apps.tsv")).unwrap();
        assert!(header.starts_with(&format!("PIPIT-INDEX-CACHE\t{FORMAT_VERSION}\n")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn fields_with_separators_survive_round_trip() {
        let root = temp_root("escape");
        let cache = IndexCache::new(&root);
        let now = base_now();
        let files = vec![CachedFile {
            id: 7,
            name: "tab\tname\\slash".to_owned(),
            path: "C:\\odd\nline\\path".to_owned(),
            group: "g\r".to_owned(),
            is_directory: false,
        }];
        cache.store_files("key", &files, now).unwrap();
        assert_eq!(cache.load_files("key", now).unwrap(), files);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn ttl_expiry_discards_and_removes_entry() {
        let root = temp_root("ttl");
        let cache = IndexCache::new(&root);
        let now = base_now();
        cache.store_apps("key", &sample_apps(), now).unwrap();
        cache.store_files("key", &sample_files(), now).unwrap();

        assert!(
            cache
                .load_apps("key", now + APPS_TTL - Duration::from_secs(1))
                .is_some()
        );
        assert!(
            cache
                .load_files("key", now + FILES_TTL - Duration::from_secs(1))
                .is_some()
        );
        assert!(cache.load_apps("key", now + APPS_TTL).is_none());
        assert!(cache.load_files("key", now + FILES_TTL).is_none());
        assert!(!cache.dir().join("apps.tsv").exists());
        assert!(!cache.dir().join("files.tsv").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn version_mismatch_is_rejected() {
        let root = temp_root("version");
        let cache = IndexCache::new(&root);
        let now = base_now();
        cache.store_apps("key", &sample_apps(), now).unwrap();
        let path = cache.dir().join("apps.tsv");
        let text = fs::read_to_string(&path).unwrap().replacen(
            &format!("PIPIT-INDEX-CACHE\t{FORMAT_VERSION}"),
            "PIPIT-INDEX-CACHE\t999",
            1,
        );
        fs::write(&path, text).unwrap();
        assert!(cache.load_apps("key", now).is_none());
        assert!(!path.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn key_mismatch_and_corrupt_files_fall_back_to_none() {
        let root = temp_root("corrupt");
        let cache = IndexCache::new(&root);
        let now = base_now();
        cache.store_apps("key-a", &sample_apps(), now).unwrap();
        cache.store_files("key-f", &sample_files(), now).unwrap();

        assert!(cache.load_apps("key-b", now).is_none());
        assert!(!cache.dir().join("apps.tsv").exists());

        let files_path = cache.dir().join("files.tsv");
        let valid = fs::read_to_string(&files_path).unwrap();
        for corrupt in [
            String::new(),
            "not a cache file".to_owned(),
            valid.lines().take(4).collect::<Vec<_>>().join("\n"),
            format!("{valid}extra\trow\n"),
            valid.replacen("count\t2", "count\t99", 1),
            valid.replacen("Desktop\t1\n", "Desktop\tx\n", 1),
        ] {
            fs::write(&files_path, &corrupt).unwrap();
            assert!(cache.load_files("key-f", now).is_none());
            assert!(!files_path.exists());
        }

        let huge = vec![b'x'; MAX_FILES_BYTES + 1];
        fs::write(&files_path, huge).unwrap();
        assert!(cache.load_files("key-f", now).is_none());
        assert!(!files_path.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn oversized_snapshot_is_truncated_to_the_hard_cap() {
        let root = temp_root("cap");
        let cache = IndexCache::new(&root);
        let now = base_now();
        let long = "x".repeat(512);
        let apps = (0..2_000)
            .map(|index| CachedApp {
                key: format!("app-{index:x}"),
                name: format!("App {index}"),
                path: format!("C:\\{long}\\app-{index}.exe"),
                group: "应用".to_owned(),
            })
            .collect::<Vec<_>>();
        cache.store_apps("key", &apps, now).unwrap();
        let path = cache.dir().join("apps.tsv");
        let len = path.metadata().unwrap().len();
        assert!(len as usize <= MAX_APPS_BYTES);
        let loaded = cache.load_apps("key", now).unwrap();
        assert!(!loaded.is_empty());
        assert!(loaded.len() < apps.len());
        assert_eq!(loaded[0], apps[0]);

        let files = (0..4_000)
            .map(|index| CachedFile {
                id: (1_u64 << 63) | index,
                name: format!("file-{index}"),
                path: format!("C:\\{long}\\file-{index}.txt"),
                group: "Documents".to_owned(),
                is_directory: false,
            })
            .collect::<Vec<_>>();
        cache.store_files("key", &files, now).unwrap();
        let len = cache.dir().join("files.tsv").metadata().unwrap().len();
        assert!(len as usize <= MAX_FILES_BYTES);
        assert!(!cache.load_files("key", now).unwrap().is_empty());
        assert!(dir_total_bytes(cache.dir()) <= MAX_TOTAL_BYTES as u64);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn store_evicts_stale_and_unknown_cache_files() {
        let root = temp_root("evict");
        let cache = IndexCache::new(&root);
        let now = base_now();
        fs::create_dir_all(cache.dir()).unwrap();
        let stale = cache.dir().join("legacy.bin");
        let leftover_tmp = cache.dir().join(".tmp-apps-old");
        fs::write(&stale, b"stale").unwrap();
        fs::write(&leftover_tmp, b"tmp").unwrap();
        cache.store_apps("key", &sample_apps(), now).unwrap();
        assert!(!stale.exists());
        assert!(!leftover_tmp.exists());
        assert!(cache.dir().join("apps.tsv").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn invalidation_key_tracks_home_roots_and_limit() {
        let home = Path::new("/home/demo");
        let roots = vec![PathBuf::from("/home/demo/Documents")];
        let base = invalidation_key(Some(home), &roots, 3_000);
        assert_eq!(base, invalidation_key(Some(home), &roots, 3_000));
        assert_ne!(
            base,
            invalidation_key(Some(Path::new("/home/other")), &roots, 3_000)
        );
        assert_ne!(base, invalidation_key(None, &roots, 3_000));
        assert_ne!(
            base,
            invalidation_key(Some(home), &[PathBuf::from("/home/demo/Downloads")], 3_000)
        );
        assert_ne!(base, invalidation_key(Some(home), &roots, 6_000));
        let reversed = vec![
            PathBuf::from("/home/demo/Downloads"),
            PathBuf::from("/home/demo/Documents"),
        ];
        let forward = vec![
            PathBuf::from("/home/demo/Documents"),
            PathBuf::from("/home/demo/Downloads"),
        ];
        assert_eq!(
            invalidation_key(Some(home), &reversed, 1),
            invalidation_key(Some(home), &forward, 1)
        );
    }
}
