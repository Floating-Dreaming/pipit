use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::commands::{AppEntry, Catalog, FileEntry, ProcessEntry, WindowEntry};
use crate::file_index;
use crate::search_text::SearchText;
use crate::windows_metrics::{ProcessSample, sample_current_process};

pub const REAL_CATALOG_TARGET: usize = 20_000;
const REAL_APP_SCAN_LIMIT: usize = 2_000;
const REAL_FILE_SCAN_LIMIT: usize = 6_000;
const REAL_WINDOW_LIMIT: usize = 500;
const REAL_PROCESS_LIMIT: usize = 300;
/// Synthetic apps take at least one fifth of the target so pinyin titles and
/// app-style ranking are exercised even when the machine has few apps.
const SYNTHETIC_APP_SHARE_DIVISOR: usize = 5;
/// Command ids are small, real app/file ids have the top bit set; keep
/// synthetic ids in disjoint middle ranges.
const SYNTHETIC_APP_ID_BASE: u64 = 100_000;
const SYNTHETIC_FILE_ID_BASE: u64 = 1_000_000;
const SYNTHETIC_APP_GROUP: &str = "基准应用";

const SYNTHETIC_APP_BASES: [&str; 24] = [
    "系统设置",
    "系统监视器",
    "文件管理器",
    "代码编辑器",
    "终端",
    "浏览器",
    "计算器",
    "日历",
    "记事本",
    "音乐播放器",
    "图片查看器",
    "任务管理器",
    "控制面板",
    "翻译工具",
    "截图工具",
    "笔记",
    "聊天客户端",
    "邮件客户端",
    "视频播放器",
    "压缩工具",
    "Code Studio",
    "Edge Lite",
    "VS Code",
    "Dev Terminal",
];
const SYNTHETIC_APP_VARIANTS: [&str; 8] = [
    "Pro",
    "Lite",
    "企业版",
    "开发版",
    "精简版",
    "2026",
    "Beta",
    "Studio",
];
const SYNTHETIC_CHINESE_STEMS: [&str; 16] = [
    "项目进度报告",
    "设计方案",
    "会议纪要",
    "需求文档",
    "发布说明",
    "测试报告",
    "预算表",
    "周报",
    "架构设计",
    "接口文档",
    "性能分析",
    "用户手册",
    "部署清单",
    "数据备份",
    "合同扫描",
    "学习笔记",
];
const SYNTHETIC_CHINESE_EXTS: [&str; 6] = [".md", ".txt", ".docx", ".pdf", ".xlsx", ".pptx"];
const SYNTHETIC_CHINESE_DIRS: [&str; 6] = [
    "项目资料",
    "设计稿",
    "会议记录",
    "测试数据",
    "版本归档",
    "客户交付",
];
const SYNTHETIC_CHINESE_GROUPS: [&str; 4] = ["文档", "下载", "桌面", "项目"];
const SYNTHETIC_LATIN_STEMS: [&str; 20] = [
    "main",
    "lib",
    "benchmark",
    "report",
    "config",
    "index",
    "search",
    "settings",
    "plugin",
    "worker",
    "router",
    "schema",
    "query",
    "store",
    "client",
    "server",
    "model",
    "view",
    "test",
    "fixture",
];
const SYNTHETIC_LATIN_EXTS: [&str; 10] = [
    ".rs", ".ts", ".tsx", ".json", ".toml", ".md", ".py", ".css", ".html", ".sql",
];
const SYNTHETIC_LATIN_DIRS: [&str; 6] =
    ["modules", "fixtures", "assets", "notes", "archive", "build"];
const SYNTHETIC_LATIN_GROUPS: [&str; 4] = ["src", "docs", "tests", "config"];

/// Fixed query set for the real-catalog benchmark. It mixes the home (empty)
/// view, single latin characters, CJK terms, full pinyin and pinyin initials,
/// multi-term queries, latin stems, and a query with no local catalog match
/// (global queries no longer append web links; explicit web scopes/prefixes do).
const REAL_CATALOG_QUERIES: [&str; 18] = [
    "",
    "s",
    "系统",
    "xitong",
    "xt",
    "wenjian",
    "wj",
    "xiangmu",
    "bg",
    "报告",
    "报告 docx",
    "code",
    "main",
    "vs",
    "terminal",
    "系统 设置",
    "xitong pro",
    "zzz-no-match",
];

pub fn real_catalog_queries() -> &'static [&'static str] {
    &REAL_CATALOG_QUERIES
}

pub fn benchmark_queries(real_catalog: bool) -> Vec<&'static str> {
    if real_catalog {
        real_catalog_queries().to_vec()
    } else {
        crate::demo_data::benchmark_queries().to_vec()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatasetSummary {
    pub target: usize,
    pub real_apps: usize,
    pub real_files: usize,
    pub real_windows: usize,
    pub real_processes: usize,
    pub synthetic_apps: usize,
    pub synthetic_files: usize,
    pub total: usize,
    pub pinyin_entries: usize,
}

/// Builds the real `Catalog` for the benchmark from this machine's installed
/// apps, file index, open windows and processes, expanded with deterministic
/// synthetic entries (many with CJK titles that carry pinyin) up to `target`
/// app/file entries.
pub fn build_real_catalog(target: usize) -> (Catalog, DatasetSummary) {
    let apps = scan_machine_apps();
    let files = scan_machine_files();
    let windows = scan_machine_windows();
    let processes = scan_machine_processes();
    build_catalog(target, apps, files, windows, processes)
}

fn scan_machine_apps() -> Vec<AppEntry> {
    pipit_platform_windows::scan_installed_apps(REAL_APP_SCAN_LIMIT)
        .into_iter()
        .filter_map(|app| {
            let parsed = app
                .key
                .strip_prefix("app-")
                .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
            let id = parsed | (1_u64 << 63);
            Some(AppEntry {
                id,
                name: app.name,
                path: app.path,
                group: app.group,
                icon: None,
            })
        })
        .collect()
}

fn scan_machine_files() -> Vec<FileEntry> {
    file_index::scan_common_files(REAL_FILE_SCAN_LIMIT)
        .into_iter()
        .map(|file| FileEntry {
            id: file.id,
            name: file.name,
            path: file.path,
            group: file.group,
            is_directory: file.is_directory,
            icon: None,
        })
        .collect()
}

fn scan_machine_windows() -> Vec<WindowEntry> {
    pipit_platform_windows::list_windows(REAL_WINDOW_LIMIT)
        .into_iter()
        .map(|window| WindowEntry {
            hwnd: window.hwnd,
            title: window.title,
            process_name: window.process_name,
        })
        .collect()
}

fn scan_machine_processes() -> Vec<ProcessEntry> {
    pipit_processes::list(REAL_PROCESS_LIMIT)
        .into_iter()
        .map(|process| ProcessEntry {
            pid: process.pid,
            name: process.name,
        })
        .collect()
}

fn build_catalog(
    target: usize,
    mut real_apps: Vec<AppEntry>,
    mut real_files: Vec<FileEntry>,
    real_windows: Vec<WindowEntry>,
    real_processes: Vec<ProcessEntry>,
) -> (Catalog, DatasetSummary) {
    if real_apps.len() > target {
        real_apps.truncate(target);
    }
    let file_slots = target - real_apps.len();
    if real_files.len() > file_slots {
        real_files.truncate(file_slots);
    }

    let real_app_count = real_apps.len();
    let real_file_count = real_files.len();
    let real_window_count = real_windows.len();
    let real_process_count = real_processes.len();
    let app_slots = (target / SYNTHETIC_APP_SHARE_DIVISOR)
        .max(real_app_count)
        .min(target);
    let synthetic_app_count = app_slots - real_app_count;
    let synthetic_file_count = target.saturating_sub(
        real_app_count
            .saturating_add(real_file_count)
            .saturating_add(synthetic_app_count),
    );

    let synthetic_apps = synthetic_apps(synthetic_app_count);
    let synthetic_files = synthetic_files(synthetic_file_count);
    let pinyin_entries = real_apps
        .iter()
        .map(|app| app.name.as_str())
        .chain(synthetic_apps.iter().map(|app| app.name.as_str()))
        .chain(real_files.iter().map(|file| file.name.as_str()))
        .chain(synthetic_files.iter().map(|file| file.name.as_str()))
        .filter(|name| SearchText::from_text(name).has_pinyin())
        .count();

    real_apps.extend(synthetic_apps);
    real_files.extend(synthetic_files);
    let total = real_apps.len() + real_files.len();

    let mut catalog = Catalog::new();
    catalog.set_apps(real_apps);
    catalog.set_windows(real_windows);
    catalog.set_processes(real_processes);
    catalog.set_files(real_files);

    let summary = DatasetSummary {
        target,
        real_apps: real_app_count,
        real_files: real_file_count,
        real_windows: real_window_count,
        real_processes: real_process_count,
        synthetic_apps: synthetic_app_count,
        synthetic_files: synthetic_file_count,
        total,
        pinyin_entries,
    };
    (catalog, summary)
}

fn synthetic_apps(count: usize) -> Vec<AppEntry> {
    (0..count)
        .map(|index| {
            let ordinal = index + 1;
            let base = SYNTHETIC_APP_BASES[index % SYNTHETIC_APP_BASES.len()];
            let variant = SYNTHETIC_APP_VARIANTS
                [(index / SYNTHETIC_APP_BASES.len()) % SYNTHETIC_APP_VARIANTS.len()];
            AppEntry {
                id: SYNTHETIC_APP_ID_BASE + index as u64,
                name: format!("{base} {variant} {ordinal:04}"),
                path: PathBuf::from(format!("C:\\PipitBench\\Programs\\app-{ordinal:05}.lnk")),
                group: SYNTHETIC_APP_GROUP.to_owned(),
                icon: None,
            }
        })
        .collect()
}

fn synthetic_files(count: usize) -> Vec<FileEntry> {
    (0..count)
        .map(|index| {
            let ordinal = index + 1;
            let is_directory = index % 10 == 8 || index % 10 == 9;
            let chinese = index % 2 == 0;
            let (name, path, group) = if is_directory {
                if chinese {
                    let base = SYNTHETIC_CHINESE_DIRS[(index / 2) % SYNTHETIC_CHINESE_DIRS.len()];
                    let group =
                        SYNTHETIC_CHINESE_GROUPS[(index / 2) % SYNTHETIC_CHINESE_GROUPS.len()];
                    let name = format!("{base}-{ordinal:05}");
                    let path = PathBuf::from(format!("C:\\PipitBench\\Files\\{group}\\{name}"));
                    (name, path, group.to_owned())
                } else {
                    let base = SYNTHETIC_LATIN_DIRS[index % SYNTHETIC_LATIN_DIRS.len()];
                    let group = SYNTHETIC_LATIN_GROUPS[index % SYNTHETIC_LATIN_GROUPS.len()];
                    let name = format!("{base}-{ordinal:05}");
                    let path = PathBuf::from(format!("C:\\PipitBench\\Files\\{group}\\{name}"));
                    (name, path, group.to_owned())
                }
            } else if chinese {
                let stem_base = SYNTHETIC_CHINESE_STEMS[index % SYNTHETIC_CHINESE_STEMS.len()];
                let extension = SYNTHETIC_CHINESE_EXTS[(index / 3) % SYNTHETIC_CHINESE_EXTS.len()];
                let group = SYNTHETIC_CHINESE_GROUPS[index % SYNTHETIC_CHINESE_GROUPS.len()];
                let stem = format!("{stem_base}-{ordinal:05}");
                let path =
                    PathBuf::from(format!("C:\\PipitBench\\Files\\{group}\\{stem}{extension}"));
                (stem, path, group.to_owned())
            } else {
                let stem_base = SYNTHETIC_LATIN_STEMS[index % SYNTHETIC_LATIN_STEMS.len()];
                let extension = SYNTHETIC_LATIN_EXTS[index % SYNTHETIC_LATIN_EXTS.len()];
                let group = SYNTHETIC_LATIN_GROUPS[index % SYNTHETIC_LATIN_GROUPS.len()];
                let stem = format!("{stem_base}-{ordinal:05}");
                let path =
                    PathBuf::from(format!("C:\\PipitBench\\Files\\{group}\\{stem}{extension}"));
                (stem, path, group.to_owned())
            };
            FileEntry {
                id: SYNTHETIC_FILE_ID_BASE + index as u64,
                name,
                path,
                group,
                is_directory,
                icon: None,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
struct MemoryRecord {
    sample_id: u32,
    phase: &'static str,
    at_unix_ms: u128,
    process: ProcessSample,
}

#[derive(Debug, Clone)]
pub struct QueryTiming {
    pub injection_to_callback_us: u64,
    pub callback_to_model_commit_us: u64,
    pub injection_to_model_commit_us: u64,
    pub injection_to_redraw_requested_us: u64,
    pub matched_rows: usize,
}

pub struct Recorder {
    output_dir: PathBuf,
    items: usize,
    target_samples: u32,
    idle_ms: u64,
    dataset: Option<DatasetSummary>,
    query_schedule: Vec<String>,
    memory: Vec<MemoryRecord>,
    startup: Vec<(&'static str, u128, u64)>,
    queries: Vec<(u32, u128, QueryTiming)>,
}

impl Recorder {
    pub fn new(
        output_dir: &Path,
        items: usize,
        target_samples: u32,
        idle_ms: u64,
    ) -> io::Result<Self> {
        fs::create_dir_all(output_dir)?;
        Ok(Self {
            output_dir: output_dir.to_path_buf(),
            items,
            target_samples,
            idle_ms,
            dataset: None,
            query_schedule: Vec::new(),
            memory: Vec::with_capacity(8),
            startup: Vec::with_capacity(8),
            queries: Vec::with_capacity(target_samples as usize),
        })
    }

    pub fn set_dataset_summary(&mut self, summary: DatasetSummary) {
        self.dataset = Some(summary);
    }

    pub fn set_query_schedule(&mut self, queries: &[&str]) {
        self.query_schedule = queries.iter().map(|query| (*query).to_owned()).collect();
    }

    pub fn record_memory(&mut self, phase: &'static str) -> Result<(), String> {
        let process = sample_current_process()?;
        let sample_id = self.memory.len() as u32 + 1;
        self.memory.push(MemoryRecord {
            sample_id,
            phase,
            at_unix_ms: unix_millis(),
            process,
        });
        Ok(())
    }

    pub fn record_startup(&mut self, phase: &'static str, duration_us: u64) {
        self.startup.push((phase, unix_millis(), duration_us));
    }

    pub fn record_query(&mut self, sequence: u32, timing: QueryTiming) {
        self.queries.push((sequence, unix_millis(), timing));
    }

    pub fn write(&self) -> io::Result<()> {
        self.write_run_info()?;
        self.write_dataset()?;
        self.write_query_schedule()?;
        self.write_memory()?;
        self.write_startup()?;
        self.write_queries()
    }

    fn write_run_info(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("run-info.txt"))?);
        writeln!(writer, "schema=m0-01-v1")?;
        writeln!(writer, "package_version={}", env!("CARGO_PKG_VERSION"))?;
        writeln!(writer, "items={}", self.items)?;
        writeln!(writer, "target_samples={}", self.target_samples)?;
        writeln!(writer, "idle_ms={}", self.idle_ms)?;
        if let Some(dataset) = &self.dataset {
            writeln!(writer, "mode=real-catalog")?;
            writeln!(writer, "dataset_entries={}", dataset.total)?;
            writeln!(writer, "dataset_pinyin_entries={}", dataset.pinyin_entries)?;
        }
        if !self.query_schedule.is_empty() {
            writeln!(writer, "query_count={}", self.query_schedule.len())?;
        }
        writeln!(writer, "slint_version=1.19.1")?;
        writeln!(writer, "renderer=software")?;
        writeln!(writer, "backend=winit")?;
        writeln!(writer, "target_os={}", std::env::consts::OS)?;
        writeln!(writer, "target_arch={}", std::env::consts::ARCH)?;
        writer.flush()
    }

    fn write_dataset(&self) -> io::Result<()> {
        let Some(dataset) = &self.dataset else {
            return Ok(());
        };
        let mut writer = BufWriter::new(File::create(self.output_dir.join("dataset.txt"))?);
        writeln!(writer, "schema=real-catalog-dataset-v1")?;
        writeln!(writer, "target={}", dataset.target)?;
        writeln!(writer, "real_apps={}", dataset.real_apps)?;
        writeln!(writer, "real_files={}", dataset.real_files)?;
        writeln!(writer, "real_windows={}", dataset.real_windows)?;
        writeln!(writer, "real_processes={}", dataset.real_processes)?;
        writeln!(writer, "synthetic_apps={}", dataset.synthetic_apps)?;
        writeln!(writer, "synthetic_files={}", dataset.synthetic_files)?;
        writeln!(writer, "total={}", dataset.total)?;
        writeln!(writer, "pinyin_entries={}", dataset.pinyin_entries)?;
        writer.flush()
    }

    fn write_query_schedule(&self) -> io::Result<()> {
        if self.query_schedule.is_empty() {
            return Ok(());
        }
        let mut writer = BufWriter::new(File::create(self.output_dir.join("query-schedule.csv"))?);
        writeln!(writer, "query_index,query")?;
        for (index, query) in self.query_schedule.iter().enumerate() {
            writeln!(writer, "{index},{}", csv_field(query))?;
        }
        writer.flush()
    }

    fn write_memory(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("memory.csv"))?);
        writeln!(
            writer,
            "sample_id,phase,at_unix_ms,private_working_set_bytes,private_commit_bytes,working_set_bytes,shared_commit_bytes,user_cpu_100ns,kernel_cpu_100ns"
        )?;
        for record in &self.memory {
            writeln!(
                writer,
                "{},{},{},{},{},{},{},{},{}",
                record.sample_id,
                record.phase,
                record.at_unix_ms,
                record.process.private_working_set_bytes,
                record.process.private_commit_bytes,
                record.process.working_set_bytes,
                record.process.shared_commit_bytes,
                record.process.user_cpu_100ns,
                record.process.kernel_cpu_100ns
            )?;
        }
        writer.flush()
    }

    fn write_startup(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("startup.csv"))?);
        writeln!(writer, "phase,at_unix_ms,duration_us")?;
        for (phase, at_unix_ms, duration_us) in &self.startup {
            writeln!(writer, "{phase},{at_unix_ms},{duration_us}")?;
        }
        writer.flush()
    }

    fn write_queries(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("queries.csv"))?);
        writeln!(
            writer,
            "sequence,at_unix_ms,injection_to_callback_us,callback_to_model_commit_us,injection_to_model_commit_us,injection_to_redraw_requested_us,matched_rows"
        )?;
        for (sequence, at_unix_ms, timing) in &self.queries {
            writeln!(
                writer,
                "{sequence},{at_unix_ms},{},{},{},{},{}",
                timing.injection_to_callback_us,
                timing.callback_to_model_commit_us,
                timing.injection_to_model_commit_us,
                timing.injection_to_redraw_requested_us,
                timing.matched_rows
            )?;
        }
        writer.flush()
    }
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

#[cfg(test)]
mod tests {
    use super::{
        REAL_CATALOG_TARGET, SYNTHETIC_APP_ID_BASE, SYNTHETIC_FILE_ID_BASE, benchmark_queries,
        build_catalog, build_real_catalog, real_catalog_queries, synthetic_apps, synthetic_files,
    };
    use crate::commands::{AppEntry, FileEntry};
    use crate::frecency::Frecency;
    use crate::search_text::SearchText;
    use crate::settings::AppSettings;
    use std::collections::HashSet;

    fn ids_unique(catalog_entries: &[(u64, &str)]) -> bool {
        let ids: HashSet<u64> = catalog_entries.iter().map(|(id, _)| *id).collect();
        ids.len() == catalog_entries.len()
    }

    #[test]
    fn synthetic_entries_reach_target_with_unique_ids_and_paths() {
        let apps = synthetic_apps(200);
        let files = synthetic_files(800);
        assert_eq!(apps.len(), 200);
        assert_eq!(files.len(), 800);

        let app_ids: Vec<_> = apps.iter().map(|app| (app.id, app.name.as_str())).collect();
        let file_ids: Vec<_> = files
            .iter()
            .map(|file| (file.id, file.name.as_str()))
            .collect();
        assert!(ids_unique(&app_ids));
        assert!(ids_unique(&file_ids));
        assert_eq!(apps[0].id, SYNTHETIC_APP_ID_BASE);
        assert_eq!(files[0].id, SYNTHETIC_FILE_ID_BASE);
        assert_ne!(apps[0].id, files[0].id);

        let app_paths: HashSet<_> = apps.iter().map(|app| app.path.clone()).collect();
        let file_paths: HashSet<_> = files.iter().map(|file| file.path.clone()).collect();
        assert_eq!(app_paths.len(), apps.len());
        assert_eq!(file_paths.len(), files.len());
        assert!(app_paths.is_disjoint(&file_paths));

        assert!(
            apps.iter()
                .any(|app| SearchText::from_text(&app.name).has_pinyin())
        );
        assert!(
            files
                .iter()
                .any(|file| SearchText::from_text(&file.name).has_pinyin())
        );
        assert!(files.iter().any(|file| file.is_directory));
        assert!(files.iter().any(|file| !file.is_directory));
    }

    #[test]
    fn build_catalog_reaches_target_and_preserves_real_entries() {
        let real_apps = vec![AppEntry {
            id: (1_u64 << 63) | 7,
            name: "Real App".to_owned(),
            path: std::path::PathBuf::from("C:\\Real\\RealApp.lnk"),
            group: "开始菜单".to_owned(),
            icon: None,
        }];
        let real_files = vec![FileEntry {
            id: (1_u64 << 63) | 9,
            name: "项目进度报告".to_owned(),
            path: std::path::PathBuf::from("C:\\Users\\Bench\\Documents\\项目进度报告.docx"),
            group: "Documents".to_owned(),
            is_directory: false,
            icon: None,
        }];

        let (catalog, summary) =
            build_catalog(1_000, real_apps, real_files, Vec::new(), Vec::new());

        assert_eq!(summary.total, 1_000);
        assert_eq!(summary.real_apps, 1);
        assert_eq!(summary.real_files, 1);
        assert_eq!(summary.synthetic_apps, 199);
        assert_eq!(summary.synthetic_files, 799);
        assert!(summary.pinyin_entries > 0);
        assert_eq!(
            summary.total,
            summary.real_apps
                + summary.real_files
                + summary.synthetic_apps
                + summary.synthetic_files
        );

        let settings = AppSettings::default();
        let frecency = Frecency::default();
        let results = catalog.search_with_settings("xitong", &frecency, &settings);
        assert!(
            results
                .iter()
                .any(|result| result.item.title.contains("系统")),
            "full pinyin should match synthetic CJK app titles"
        );
        let initials = catalog.search_with_settings("xt", &frecency, &settings);
        assert!(
            initials
                .iter()
                .any(|result| result.item.title.contains("系统")),
            "pinyin initials should match synthetic CJK app titles"
        );
        let file_results = catalog.search_with_settings("xiangmu", &frecency, &settings);
        assert!(
            file_results
                .iter()
                .any(|result| result.item.title.contains("项目进度报告")),
            "file pinyin should match the real Chinese file stem"
        );
        let real = catalog.search_with_settings("Real App", &frecency, &settings);
        assert!(real.iter().any(|result| result.item.title == "Real App"));
    }

    #[test]
    fn build_catalog_truncates_when_real_entries_exceed_target() {
        let apps: Vec<AppEntry> = (0..5)
            .map(|index| AppEntry {
                id: 10 + index,
                name: format!("App {index}"),
                path: std::path::PathBuf::from(format!("C:\\Apps\\{index}.lnk")),
                group: "Apps".to_owned(),
                icon: None,
            })
            .collect();
        let files: Vec<FileEntry> = (0..5)
            .map(|index| FileEntry {
                id: 20 + index,
                name: format!("file{index}"),
                path: std::path::PathBuf::from(format!("C:\\Files\\file{index}.txt")),
                group: "Files".to_owned(),
                is_directory: false,
                icon: None,
            })
            .collect();

        let (_catalog, summary) = build_catalog(3, apps, files, Vec::new(), Vec::new());
        assert_eq!(summary.total, 3);
        assert_eq!(summary.real_apps, 3);
        assert_eq!(summary.real_files, 0);
        assert_eq!(summary.synthetic_apps, 0);
        assert_eq!(summary.synthetic_files, 0);
        assert_eq!(summary.pinyin_entries, 0);

        let (_empty, summary) = build_catalog(0, Vec::new(), Vec::new(), Vec::new(), Vec::new());
        assert_eq!(summary.total, 0);
    }

    #[test]
    fn query_sets_cover_expected_shapes() {
        let queries = real_catalog_queries();
        assert!(queries.contains(&""));
        assert!(
            queries
                .iter()
                .any(|query| query.chars().any(|c| c > '\u{7f}'))
        );
        assert!(queries.iter().any(|query| query == &"xitong"));
        assert!(queries.iter().any(|query| query.contains(' ')));
        assert!(queries.len() >= 12);
        assert_eq!(benchmark_queries(true).len(), queries.len());
        assert_eq!(benchmark_queries(false).len(), 8);
    }

    #[test]
    fn benchmark_queries_exercise_the_built_catalog() {
        let (catalog, summary) =
            build_catalog(2_000, Vec::new(), Vec::new(), Vec::new(), Vec::new());
        assert_eq!(summary.total, 2_000);
        let settings = AppSettings::default();
        let frecency = Frecency::default();
        for query in real_catalog_queries() {
            let count = catalog
                .search_with_settings(query, &frecency, &settings)
                .len();
            match *query {
                "zzz-no-match" => {
                    assert!(
                        count <= 3,
                        "no-match query should not match catalog entries"
                    );
                }
                // "main" only matches real-machine entries; the synthetic
                // dataset never emits a latin "main" stem.
                "main" => {}
                _ => assert!(count > 0, "query `{query}` returned no results"),
            }
        }
    }

    /// Manual release-only probe for the kernel-side
    /// `Catalog::search_with_settings` cost on the real dataset (excludes the
    /// Slint model commit). Run with:
    /// `cargo test --release -p pipit --locked real_catalog_search_cost_probe -- --ignored --nocapture`
    #[test]
    #[ignore = "scans this machine's apps and files to build the real catalog"]
    fn real_catalog_search_cost_probe() {
        use std::time::Instant;

        let (catalog, summary) = build_real_catalog(REAL_CATALOG_TARGET);
        println!("dataset {summary:?}");
        let settings = AppSettings::default();
        let frecency = Frecency::default();
        for query in real_catalog_queries() {
            let mut best_us = u64::MAX;
            let mut result_count = 0;
            for _ in 0..5 {
                let started = Instant::now();
                let results = catalog.search_with_settings(query, &frecency, &settings);
                best_us = best_us.min(started.elapsed().as_micros() as u64);
                result_count = results.len();
            }
            println!("query {query:?}: best {best_us} us, results {result_count}");
        }
    }
}
