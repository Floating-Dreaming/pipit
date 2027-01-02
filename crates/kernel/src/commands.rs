use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use pipit_protocol::{ClipboardPayload, IconImage, LauncherItem};

use crate::kernel::clipboard::{
    clipboard_entry_matches, clipboard_text_stats, clipboard_title, filter_allows_images,
    filter_terms, format_bytes,
};

use crate::context_actions::{
    HOST_SOURCE_FILES, HOST_SOURCE_PATH, HostContextKind, HostContextTarget,
};
use crate::frecency::Frecency;
use crate::plugin_packages::{
    InstalledPlugin, PluginActionSpec, PluginSettingsCache, expand_plugin_template,
    plugin_setting_defaults, plugin_visual,
};
use crate::quicklinks::{self, LinkCommand, QuickLink, QuickLinks};
use crate::search_text::{
    SearchText, contains_latin_term, is_short_latin_term, short_latin_whole_word_matches_lower,
};
use crate::settings::{AppSettings, MAX_SUGGESTION_LIMIT, MIN_SUGGESTION_LIMIT, MatchPriorityRule};

const MAX_RESULTS: usize = 200;

#[cfg(windows)]
const QUICKLINKS_FILE_PATH: &str = "%LOCALAPPDATA%\\Pipit\\quicklinks.tsv";
#[cfg(target_os = "macos")]
const QUICKLINKS_FILE_PATH: &str = "~/Library/Application Support/Pipit/quicklinks.tsv";
#[cfg(not(any(windows, target_os = "macos")))]
const QUICKLINKS_FILE_PATH: &str = "~/.local/share/pipit/quicklinks.tsv";

#[cfg(windows)]
const QUICKLINKS_FILE_HINT: &str = "打开 %LOCALAPPDATA%\\Pipit\\quicklinks.tsv";
#[cfg(target_os = "macos")]
const QUICKLINKS_FILE_HINT: &str = "打开 ~/Library/Application Support/Pipit/quicklinks.tsv";
#[cfg(not(any(windows, target_os = "macos")))]
const QUICKLINKS_FILE_HINT: &str = "打开 ~/.local/share/pipit/quicklinks.tsv";

#[cfg(windows)]
const FOLDERS_FILE_HINT: &str = "打开 %LOCALAPPDATA%\\Pipit\\folders.txt";
#[cfg(target_os = "macos")]
const FOLDERS_FILE_HINT: &str = "打开 ~/Library/Application Support/Pipit/folders.txt";
#[cfg(not(any(windows, target_os = "macos")))]
const FOLDERS_FILE_HINT: &str = "打开 ~/.local/share/pipit/folders.txt";

#[cfg(windows)]
const DATA_DIR_HINT: &str =
    "打开 %LOCALAPPDATA%\\Pipit，其中包含 quicklinks.tsv、folders.txt、frecency.tsv 和 icons。";
#[cfg(target_os = "macos")]
const DATA_DIR_HINT: &str = "打开 ~/Library/Application Support/Pipit，其中包含 quicklinks.tsv、folders.txt、frecency.tsv 和 icons。";
#[cfg(not(any(windows, target_os = "macos")))]
const DATA_DIR_HINT: &str =
    "打开 ~/.local/share/pipit，其中包含 quicklinks.tsv、folders.txt、frecency.tsv 和 icons。";
const RULE_TIER: i32 = 100_000;
const WINDOW_DEMOTION: i32 = RULE_TIER * 6;
const PROCESS_DEMOTION: i32 = RULE_TIER * 8;

/// 剪贴板关键词族（K7′）：与 `clipboard_prefix_search` 的裸关键词一致，
/// 也同步进 `ScopeRegistry` 的 clipboard scope keywords。
pub fn is_clipboard_keyword(query: &str) -> bool {
    let lower = query.trim().to_lowercase();
    matches!(
        lower.as_str(),
        "clip" | "clipboard" | "jqb" | "jtb" | "剪贴板" | "剪切板" | "剪切"
    )
}

const SHELL_APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";

/// Windows Start-menu AppsFolder entries (UWP/MSIX and packaged Win32 apps)
/// use a synthetic `shell:AppsFolder\<AppUserModelID>` path with no file on
/// disk. File-only actions must be hidden for them.
pub fn is_shell_app_path(path: &std::path::Path) -> bool {
    path.to_str().is_some_and(|text| {
        text.get(..SHELL_APPS_FOLDER_PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(SHELL_APPS_FOLDER_PREFIX))
            && text.len() > SHELL_APPS_FOLDER_PREFIX.len()
    })
}

/// Extra search aliases for installed apps whose common English brand name is
/// not derivable from the shortcut title or pinyin (for example 微信→wechat,
/// 夸克→quark, Visual Studio Code→vscode).
fn app_alias_keywords(name: &str, path: &std::path::Path) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let mut aliases: Vec<String> = Vec::new();
    const TABLE: &[(&str, &[&str])] = &[
        ("微信", &["wechat", "weixin"]),
        ("weixin", &["wechat", "微信"]),
        ("wechat", &["weixin", "微信"]),
        ("qq", &["tencent qq", "腾讯qq", "tim"]),
        ("腾讯qq", &["qq", "tencent"]),
        ("腾讯会议", &["tencent meeting", "wemeet"]),
        ("酷狗音乐", &["kugou", "kugou music"]),
        ("夸克", &["quark"]),
        ("联想电脑管家", &["lenovo", "lenovo pc manager"]),
        ("网易云音乐", &["netease", "cloudmusic"]),
        ("钉钉", &["dingtalk"]),
        ("飞书", &["feishu", "lark"]),
        ("百度网盘", &["baidu netdisk", "baidudisk"]),
        ("哔哩哔哩", &["bilibili"]),
        ("腾讯视频", &["tencent video"]),
        ("爱奇艺", &["iqiyi"]),
        ("优酷", &["youku"]),
        ("淘宝", &["taobao"]),
        ("支付宝", &["alipay"]),
        ("抖音", &["douyin", "tiktok"]),
        ("小红书", &["xiaohongshu", "rednote"]),
        ("剪映", &["capcut", "jianying"]),
        ("迅雷", &["xunlei", "thunder"]),
        ("向日葵", &["sunlogin"]),
        ("设置", &["settings"]),
        ("记事本", &["notepad"]),
        ("计算器", &["calculator", "calc"]),
        ("终端", &["terminal", "windows terminal"]),
        ("命令提示符", &["cmd", "command prompt"]),
        ("文件资源管理器", &["explorer", "file explorer"]),
        ("任务管理器", &["task manager", "taskmgr"]),
        ("控制面板", &["control panel"]),
        ("画图", &["paint", "mspaint"]),
        ("截图工具", &["snipping tool", "screenshot"]),
        ("相机", &["camera"]),
        ("照片", &["photos"]),
        ("便笺", &["sticky notes"]),
        ("时钟", &["clock"]),
        ("天气", &["weather"]),
        ("日历", &["calendar"]),
        ("录音机", &["sound recorder", "recorder"]),
        ("媒体播放器", &["media player"]),
        ("windows 安全中心", &["windows security", "defender"]),
        ("microsoft store", &["store"]),
        ("microsoft edge", &["edge", "浏览器"]),
        ("google chrome", &["chrome", "浏览器"]),
        ("visual studio code", &["vscode", "vs code"]),
        ("visual studio", &["vs"]),
        ("wps office", &["wps", "kingsoft"]),
        ("chatgpt", &["codex", "openai"]),
        ("outlook", &["mail", "邮件"]),
        ("microsoft to do", &["todo"]),
    ];
    for (key, values) in TABLE {
        if lower == *key || (key.is_ascii() && key.contains(' ') && lower.contains(key)) {
            aliases.extend(values.iter().map(|value| (*value).to_owned()));
        }
    }
    if !is_shell_app_path(path)
        && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        && stem.is_ascii()
        && stem.len() >= 3
        && !stem.eq_ignore_ascii_case(&lower)
    {
        aliases.push(stem.to_ascii_lowercase());
    }
    aliases.sort();
    aliases.dedup();
    aliases
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowLayout {
    Maximize,
    Minimize,
    Restore,
    Left,
    Right,
    TopLeft,
    TopRight,
    Center,
    /// Keep the target window above normal windows (`HWND_TOPMOST`).
    Topmost,
    /// Restore the target window to the normal z-order (`HWND_NOTOPMOST`).
    UnpinTopmost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(&'static str),
    OpenPath(PathBuf),
    OpenPathNewInstance(PathBuf),
    OpenPathAsAdmin(PathBuf),
    OpenPathInTerminal(PathBuf),
    RevealPath(PathBuf),
    #[cfg(not(target_os = "macos"))]
    MoveToRecycleBin(PathBuf),
    OpenUri(String),
    CopyText(String),
    FillQuery(String),
    FillSearchQuery(String),
    DeleteSearchHistory(String),
    EnableClipboard,
    EnableClipboardPersistent,
    DisableClipboard,
    ClearClipboard,
    Layout(isize, WindowLayout),
    FocusWindow(isize),
    TerminateProcess {
        pid: u32,
        name: String,
    },
    LockWorkstation,
    OpenRecycleBin,
    EmptyRecycleBin,
    SleepSystem,
    RestartSystem,
    PowerOffSystem,
    LogOffUser,
    ConfirmQuit,
    QuickLinkAdd {
        keyword: String,
        title: String,
        url_template: String,
    },
    QuickLinkRemove(String),
    OpenQuickLinksFile,
    OpenSearchFoldersFile,
    RefreshFileIndex,
    OpenDataFolder,
    CopyClipboardEntry(u64),
    PinClipboardEntry(u64),
    RemoveClipboardEntry(u64),
    ClearPinnedClipboard,
    ShowQrCode(String),
    OpenSettings,
    OpenMonitor,
    ShowAbout,
    OpenClipboardPage,
    OpenJsonTool,
    OpenDiffTool,
    OpenWindowsPage,
    OpenPluginPage {
        plugin_id: String,
        page_id: String,
    },
    Notify {
        title: String,
        body: String,
    },
    PluginCommand {
        plugin_id: String,
        command_id: String,
        argument: String,
    },
    OpenDynamicDetail {
        plugin_id: String,
        result_key: u64,
    },
    DynamicEnterScope {
        plugin_id: String,
        scope_id: String,
    },
    DynamicRetryQuery {
        plugin_id: String,
    },
    OpenPluginSettings {
        plugin_id: String,
    },
    /// A rejected action (for example an unknown dynamic action kind from a
    /// V5+ plugin). Executing it reports the message instead of acting.
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub sequence: u64,
    pub payload: ClipboardPayload,
}

impl ClipboardEntry {
    /// The text of a text entry; `None` for image entries.
    pub fn text(&self) -> Option<&str> {
        match &self.payload {
            ClipboardPayload::Text { text } => Some(text),
            ClipboardPayload::Image(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub group: String,
    pub icon: Option<IconImage>,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub group: String,
    pub is_directory: bool,
    pub icon: Option<IconImage>,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub item: LauncherItem,
    pub action: Action,
    pub plugin_id: Option<String>,
    /// 内置能力的遥测归类 ID；第三方插件用 `plugin_id`。
    #[allow(dead_code)]
    pub telemetry_id: Option<String>,
    /// 插件声明的辅助动作列表（`Ctrl+K` 面板展示）。
    pub secondary_actions: Vec<(String, Action)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupKind {
    Application,
    System,
    SystemSettings,
    QuickLink,
    DevTools,
    Window,
    Folder,
    Other,
}

fn group_kind_for(group: &str) -> GroupKind {
    match group {
        "应用" => GroupKind::Application,
        "系统" | "电源" => GroupKind::System,
        "系统设置" => GroupKind::SystemSettings,
        "快捷链接" => GroupKind::QuickLink,
        "开发工具" => GroupKind::DevTools,
        "窗口" | "窗口管理" => GroupKind::Window,
        "文件夹" => GroupKind::Folder,
        _ => GroupKind::Other,
    }
}

/// 一个被 intern 的关键词：小写文本与由它派生的、跨命令共享的 `SearchText`。
#[derive(Clone, Debug)]
struct KeywordEntry {
    text: String,
    search: SearchText,
}

/// 随 `Catalog` 存活的关键词 intern 表；条目数由唯一关键词词表决定（有界）。
#[derive(Clone, Debug, Default)]
struct KeywordTable {
    entries: HashMap<String, Arc<KeywordEntry>>,
}

impl KeywordTable {
    fn intern(&mut self, keyword: &str) -> Arc<KeywordEntry> {
        let lowered = keyword.to_lowercase();
        if let Some(entry) = self.entries.get(&lowered) {
            return Arc::clone(entry);
        }
        let entry = Arc::new(KeywordEntry {
            text: lowered.clone(),
            search: SearchText::from_text(&lowered),
        });
        self.entries.insert(lowered, Arc::clone(&entry));
        entry
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<SearchText>() == 240);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Command>() == 800);

#[derive(Clone, Debug)]
struct Command {
    item: LauncherItem,
    action: Action,
    plugin_id: Option<String>,
    context_target: Option<HostContextTarget>,
    /// 内置能力的遥测归类 ID（如 `builtin.apps`）。
    /// 第三方插件用 `plugin_id`，内置能力不在 `.pipitpkg` 列表里，
    /// 没有这个字段的话性能面板永远看不到它们的耗时。
    telemetry_id: Option<String>,
    secondary_actions: Vec<(String, Action)>,
    keywords: Vec<Arc<KeywordEntry>>,
    title_search: SearchText,
    title_lower: String,
    subtitle_lower: String,
    group_lower: String,
    group_kind: GroupKind,
    /// `99 - title_lower.chars().count().min(60)`，前缀/包含规则的固定分数项。
    title_length_score: i32,
    /// 单个合并字符串：所有规则可能搜索的小写文本。用于在跑完整规则前先做一次
    /// `contains` 预过滤；它只可能产生假阳性（跨字段拼接），不会漏掉匹配项。
    /// 前缀 `[..match_high_len]` 是高优先级规则（Exact 到 WordInitials）
    /// 会读取的字段，用于在堆已满时跳过整个高优先级规则段。
    match_high_len: u32,
    match_haystack: String,
    /// `is_home_app(&item.title)`，首页建议路径预计算，避免每次空查询对所有应用做规则判断。
    home_curated: bool,
    /// `is_low_value_home_app(&item.title, &item.group)`，同上。
    low_value_home: bool,
    priority: u8,
}

impl Command {
    fn new(
        item: LauncherItem,
        action: Action,
        keywords: &[&str],
        keyword_table: &mut KeywordTable,
        priority: u8,
    ) -> Self {
        let title_search = SearchText::from_text(&item.title);
        let title_lower = item.title.to_lowercase();
        let title_length_score = 99 - title_lower.chars().count().min(60) as i32;
        let subtitle_lower = if matches!(&action, Action::TerminateProcess { .. }) {
            String::new()
        } else {
            item.subtitle.to_lowercase()
        };
        let group_lower = item.group.to_lowercase();
        let group_kind = group_kind_for(&item.group);
        let telemetry_id = telemetry_id_for_group(&item.group);
        let home_curated = is_home_app(&item.title);
        let low_value_home = is_low_value_home_app(&item.title, &item.group);
        let keywords = keywords
            .iter()
            .map(|keyword| keyword_table.intern(keyword))
            .collect::<Vec<_>>();
        let mut command = Self {
            item,
            action,
            plugin_id: None,
            context_target: None,
            telemetry_id,
            secondary_actions: Vec::new(),
            keywords,
            title_search,
            title_lower,
            subtitle_lower,
            group_lower,
            group_kind,
            title_length_score,
            match_high_len: 0,
            match_haystack: String::new(),
            home_curated,
            low_value_home,
            priority,
        };
        command.refresh_match_haystack();
        command
    }

    fn refresh_match_haystack(&mut self) {
        let mut haystack = String::new();
        haystack.push_str(&self.title_lower);
        haystack.push_str(self.title_search.pinyin_full());
        haystack.push_str(self.title_search.pinyin_initials());
        haystack.push_str(self.title_search.word_initials());
        for keyword in &self.keywords {
            haystack.push_str(&keyword.text);
        }
        self.match_high_len = haystack.len() as u32;
        haystack.push_str(self.title_search.short_word_initials());
        haystack.push_str(self.title_search.latin_text());
        for keyword in &self.keywords {
            haystack.push_str(keyword.search.pinyin_initials());
            haystack.push_str(keyword.search.short_word_initials());
            haystack.push_str(keyword.search.latin_text());
        }
        haystack.push_str(&self.group_lower);
        if self.subtitle_lower.is_empty() && !self.item.subtitle.is_empty() {
            // 进程项的 subtitle_lower 为空（历史行为），但短拉丁 Context 规则
            // 仍会在原始 subtitle 上做整词匹配，预过滤不能漏掉它。
            haystack.push_str(&self.item.subtitle.to_lowercase());
        } else {
            haystack.push_str(&self.subtitle_lower);
        }
        self.match_haystack = haystack;
    }

    fn to_search_result(&self) -> SearchResult {
        SearchResult {
            item: self.item.clone(),
            action: self.action.clone(),
            plugin_id: self.plugin_id.clone(),
            telemetry_id: self.telemetry_id.clone(),
            secondary_actions: self.secondary_actions.clone(),
        }
    }
}

/// Which host-owned dynamic sources participate in a catalog search. The
/// global "全部" search uses the configured default-search toggles; locked
/// scopes enable only their own sources so opening a tab can still search
/// deep data without paying for every other source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogSourcePolicy {
    pub apps: bool,
    pub files: bool,
    pub windows: bool,
    pub processes: bool,
}

impl CatalogSourcePolicy {
    pub const ALL: Self = Self {
        apps: true,
        files: true,
        windows: true,
        processes: true,
    };

    pub fn none() -> Self {
        Self {
            apps: false,
            files: false,
            windows: false,
            processes: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Catalog {
    commands: Vec<Command>,
    keyword_table: KeywordTable,
    apps: Vec<Command>,
    files: Vec<Command>,
    windows: Vec<Command>,
    window_entries: Vec<WindowEntry>,
    processes: Vec<Command>,
    plugin_commands: Vec<Command>,
    plugin_prefixes: Vec<PluginPrefixEntry>,
    plugin_settings_cache: PluginSettingsCache,
    clipboard_enabled: bool,
    clipboard_page_enabled: bool,
    clipboard_entries: Vec<ClipboardEntry>,
    pinned_clipboard: Vec<u64>,
    quicklinks: QuickLinks,
    /// Mirrors the bundled first-party `developer-tools` plugin's enabled
    /// state for the remaining static host tool commands/pages. Defaults to
    /// true for kernel fixtures without a loaded plugin list.
    developer_tools_enabled: bool,
}

#[derive(Clone, Debug)]
struct PluginPrefixEntry {
    prefix: String,
    id: u64,
    plugin_id: String,
    plugin_name: String,
    title: String,
    subtitle: String,
    action: PluginActionSpec,
    secondary_actions: Vec<(String, PluginActionSpec)>,
    icon_kind: String,
    icon_text: String,
    accent: u8,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    pub fn new() -> Self {
        let mut commands = Vec::new();
        let mut keyword_table = KeywordTable::default();
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            1,
            "打开记事本",
            "快速记录文本与临时笔记",
            "启动 Windows 记事本。Pipit 只打开应用，不读取或改写任何文档。",
            "应用",
            "记",
            3,
            Action::Launch("notepad.exe"),
            &[
                "notepad",
                "note",
                "记事本",
                "便签",
                "文本",
                "jishiben",
                "jsb",
            ],
            100,
        );
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            2,
            "打开文件资源管理器",
            "浏览文件、下载和此电脑",
            "启动 Windows 文件资源管理器，进入默认起始位置。",
            "应用",
            "文",
            3,
            Action::Launch("explorer.exe"),
            &[
                "explorer",
                "files",
                "文件",
                "文件夹",
                "资源管理器",
                "此电脑",
                "zyglq",
            ],
            95,
        );
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            4,
            "打开计算器",
            "启动 Windows 计算器",
            "启动系统计算器应用。也可以直接在 Pipit 搜索框输入算式获得即时结果。",
            "应用",
            "算",
            4,
            Action::Launch("calc.exe"),
            &["calculator", "calc", "计算器", "算数", "jisuanqi", "jsq"],
            85,
        );
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            5,
            "打开终端（PowerShell）",
            "启动 PowerShell 命令行",
            "启动 Windows PowerShell。命令执行发生在独立终端窗口，不占用 Pipit 主进程。",
            "应用",
            ">_",
            5,
            Action::Launch("powershell.exe"),
            &["powershell", "terminal", "终端", "命令行", "shell", "zd"],
            80,
        );
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            6,
            "打开任务管理器",
            "查看进程、性能和启动项",
            "启动 Windows 任务管理器以查看进程与系统资源。",
            "应用",
            "任",
            1,
            Action::Launch("taskmgr.exe"),
            &[
                "task manager",
                "taskmgr",
                "任务管理器",
                "进程",
                "性能",
                "rwglq",
            ],
            75,
        );
        #[cfg(windows)]
        add(
            &mut commands,
            &mut keyword_table,
            7,
            "打开控制面板",
            "经典 Windows 控制面板",
            "启动经典 Windows 控制面板。",
            "系统",
            "控",
            1,
            Action::Launch("control.exe"),
            &["control panel", "control", "控制面板"],
            70,
        );
        if let Some(profile) = crate::file_index::profile_dir() {
            for (id, title, subtitle, folder, icon, accent, keywords, priority) in [
                (
                    13,
                    "打开下载文件夹",
                    "快速查看浏览器下载的文件",
                    "Downloads",
                    "下",
                    2,
                    &["downloads", "下载", "文件", "xiazai"][..],
                    48,
                ),
                (
                    14,
                    "打开文档文件夹",
                    "浏览文档与工作文件",
                    "Documents",
                    "档",
                    3,
                    &["documents", "文档", "文件", "wendang"][..],
                    47,
                ),
                (
                    15,
                    "打开桌面",
                    "浏览桌面上的文件和快捷方式",
                    "Desktop",
                    "桌",
                    0,
                    &["desktop", "桌面", "文件", "zhuomian"][..],
                    46,
                ),
            ] {
                add(
                    &mut commands,
                    &mut keyword_table,
                    id,
                    title,
                    subtitle,
                    "在文件管理器中打开常用文件夹。",
                    "文件夹",
                    icon,
                    accent,
                    Action::OpenPath(profile.join(folder)),
                    keywords,
                    priority,
                );
            }
        }
        add(
            &mut commands,
            &mut keyword_table,
            22,
            "编辑快捷链接",
            QUICKLINKS_FILE_HINT,
            "每行格式：keyword<TAB>title<TAB>https://example.com/search?q={query}。保存后重启 Pipit 生效。",
            "快捷链接",
            "链",
            4,
            Action::OpenQuickLinksFile,
            &["link", "quicklink", "快捷链接", "网页搜索", "lianjie"],
            39,
        );
        for (id, title, subtitle, description, icon, accent, action, keywords, priority) in [
            (
                19,
                "锁定屏幕",
                "立即锁定屏幕",
                "锁定当前屏幕，不退出应用，也不丢失未保存状态。",
                "锁",
                1,
                Action::LockWorkstation,
                &["lock", "锁定", "锁屏", "锁定工作站", "suoping"][..],
                41,
            ),
            (
                20,
                "打开回收站",
                "查看和恢复已删除的文件",
                "打开 Windows 回收站。",
                "回",
                2,
                Action::OpenRecycleBin,
                &[
                    "recycle bin",
                    "recycle",
                    "回收站",
                    "删除",
                    "huishouzhan",
                    "hsz",
                ][..],
                40,
            ),
            (
                21,
                "退出 Pipit",
                "完全关闭 Pipit",
                "退出前显示原生确认框，避免误触导致托盘与热键退出。",
                "退",
                1,
                Action::ConfirmQuit,
                &["quit", "exit", "退出", "关闭", "tuichu"][..],
                0,
            ),
        ] {
            add(
                &mut commands,
                &mut keyword_table,
                id,
                title,
                subtitle,
                description,
                "系统",
                icon,
                accent,
                action,
                keywords,
                priority,
            );
        }
        for (id, title, subtitle, description, icon, accent, action, keywords, priority) in [
            (
                23,
                "清空回收站",
                "永久删除回收站中的文件",
                "先弹出原生确认框，确认后清空当前用户的回收站；此操作不可撤销。",
                "清",
                1,
                Action::EmptyRecycleBin,
                &[
                    "empty recycle bin",
                    "recycle",
                    "回收站",
                    "清空回收站",
                    "qingkong",
                ][..],
                39,
            ),
            (
                24,
                "睡眠",
                "让电脑进入睡眠状态",
                "先弹出原生确认框，确认后让电脑进入睡眠；未保存的工作会保持打开。",
                "眠",
                4,
                Action::SleepSystem,
                &["sleep", "睡眠", "休眠", "shuimian", "sp"][..],
                38,
            ),
            (
                25,
                "重启电脑",
                "重新启动 Windows",
                "先弹出原生确认框，确认后重新启动电脑；请先保存正在编辑的文件。",
                "重",
                0,
                Action::RestartSystem,
                &["restart", "reboot", "重启", "重新启动", "chongqi", "cq"][..],
                15,
            ),
            (
                26,
                "关机",
                "关闭 Windows 并断电",
                "先弹出原生确认框，确认后关闭电脑；请先保存正在编辑的文件。",
                "关",
                1,
                Action::PowerOffSystem,
                &["shutdown", "power off", "关机", "guanji", "gj"][..],
                14,
            ),
            (
                27,
                "注销",
                "退出当前 Windows 用户",
                "先弹出原生确认框，确认后注销当前用户；未保存的工作可能丢失。",
                "注",
                3,
                Action::LogOffUser,
                &[
                    "log off",
                    "logout",
                    "sign out",
                    "注销",
                    "退出用户",
                    "zhuxiao",
                ][..],
                13,
            ),
        ] {
            add(
                &mut commands,
                &mut keyword_table,
                id,
                title,
                subtitle,
                description,
                "电源",
                icon,
                accent,
                action,
                keywords,
                priority,
            );
        }
        for (id, title, subtitle, description, icon, accent, action, keywords, priority) in [
            (
                28,
                "刷新文件索引",
                "重新扫描常用目录与 folders.txt 中的目录",
                "在后台重新扫描文件并替换当前文件结果；不会阻塞搜索框。",
                "刷",
                2,
                Action::RefreshFileIndex,
                &[
                    "refresh index",
                    "reindex",
                    "刷新索引",
                    "文件索引",
                    "shuaxin",
                ][..],
                36,
            ),
            (
                29,
                "搜索文件夹配置",
                FOLDERS_FILE_HINT,
                "每行写一个绝对目录路径，保存后重启 Pipit 或执行“刷新文件索引”即可搜索这些目录。",
                "夹",
                3,
                Action::OpenSearchFoldersFile,
                &["folders", "搜索文件夹", "folders.txt", "添加目录", "mulu"][..],
                35,
            ),
            (
                30,
                "打开 Pipit 数据目录",
                "查看快捷链接、常用度与图标缓存",
                DATA_DIR_HINT,
                "目",
                4,
                Action::OpenDataFolder,
                &["data", "config", "设置", "数据目录", "配置", "shezhi"][..],
                34,
            ),
        ] {
            add(
                &mut commands,
                &mut keyword_table,
                id,
                title,
                subtitle,
                description,
                "系统",
                icon,
                accent,
                action,
                keywords,
                priority,
            );
        }
        add(
            &mut commands,
            &mut keyword_table,
            36,
            "打开剪贴板历史",
            "进入剪贴板页面 · 可筛选、复制、固定和删除",
            "打开由内置剪贴板插件提供的下方页面。回车即可进入完整历史，支持筛选、固定、删除与清空；可在设置中关闭此页面入口。",
            "剪贴板",
            "剪",
            4,
            Action::OpenClipboardPage,
            &[
                "clipboard",
                "clip",
                "剪贴板",
                "剪切板",
                "剪切",
                "历史",
                "剪贴板历史",
                "jianqieban",
                "jqb",
                "jtb",
            ],
            60,
        );
        add(
            &mut commands,
            &mut keyword_table,
            16,
            "开启剪贴板历史",
            "仅在内存中记录最近复制的文本",
            "首次使用必须由你主动开启。仅监听文本，忽略密码管理器标记和其他敏感格式；历史最多保留 100 条，退出 Pipit 后清空。",
            "Pipit",
            "剪",
            4,
            Action::EnableClipboard,
            &[
                "clipboard",
                "clip",
                "剪贴板",
                "剪切板",
                "历史",
                "开启",
                "jianqieban",
                "jqb",
                "jtb",
            ],
            44,
        );
        add(
            &mut commands,
            &mut keyword_table,
            31,
            "开启剪贴板历史（持久保存）",
            "跨重启保存文本历史",
            "主动开启后，只保存通过敏感格式过滤的文本；文本以明文保存在本机数据目录，最多 100 条、512 KiB，关闭或清空时删除存储。",
            "Pipit",
            "存",
            2,
            Action::EnableClipboardPersistent,
            &[
                "clipboard persist",
                "clipboard history",
                "剪贴板",
                "剪切板",
                "持久保存",
                "持久化",
                "jianqieban",
                "jqb",
                "jtb",
            ],
            41,
        );
        add(
            &mut commands,
            &mut keyword_table,
            17,
            "关闭剪贴板历史",
            "停止监听并清除内存中的记录",
            "立即移除剪贴板监听器并清空本次会话保存的文本记录。",
            "Pipit",
            "剪",
            1,
            Action::DisableClipboard,
            &[
                "clipboard",
                "clip",
                "剪贴板",
                "剪切板",
                "jqb",
                "jtb",
                "关闭",
                "停止",
            ],
            43,
        );
        add(
            &mut commands,
            &mut keyword_table,
            32,
            "取消全部固定剪贴板",
            "只取消固定标记，不删除记录",
            "用于恢复剪贴板历史按时间排序。",
            "Pipit",
            "钉",
            2,
            Action::ClearPinnedClipboard,
            &["unpin", "取消固定", "剪贴板固定", "quxiaoguding"],
            41,
        );
        add(
            &mut commands,
            &mut keyword_table,
            34,
            "Pipit 设置",
            "配置建议内容、快捷键、插件和项目目录",
            "打开 Pipit 设置窗口：自定义首页建议分类、全局热键、内置插件开关、自定义搜索目录与快捷链接。",
            "Pipit",
            "设",
            0,
            Action::OpenSettings,
            &[
                "settings",
                "preferences",
                "config",
                "pipit 设置",
                "偏好设置",
                "设置",
                "插件",
                "快捷键",
                "shezhi",
                "chajian",
            ],
            45,
        );
        add(
            &mut commands,
            &mut keyword_table,
            35,
            "性能监控",
            "实时查看 Pipit 内存、CPU、搜索延迟与插件状态",
            "打开设置中的性能监控页，查看内存、CPU、搜索延迟与插件运行状态。",
            "Pipit",
            "监",
            2,
            Action::OpenMonitor,
            &[
                "monitor",
                "perf",
                "performance",
                "性能",
                "监控",
                "性能监控",
                "xnjk",
                "neicun",
            ],
            44,
        );
        add(
            &mut commands,
            &mut keyword_table,
            33,
            "关于 Pipit",
            "版本、开源许可与 Slint 署名",
            "打开 About 窗口，可查看版本并访问 Slint 官网。",
            "Pipit",
            "P",
            0,
            Action::ShowAbout,
            &["about", "关于", "版本", "license", "guanyu"],
            33,
        );
        add(
            &mut commands,
            &mut keyword_table,
            18,
            "清空剪贴板历史",
            "删除当前会话的全部剪贴板记录",
            "只清空 Pipit 内存中的剪贴板历史，不改写系统当前剪贴板内容。",
            "Pipit",
            "清",
            3,
            Action::ClearClipboard,
            &[
                "clipboard",
                "clip",
                "剪贴板",
                "剪切板",
                "jqb",
                "jtb",
                "清空",
                "删除",
            ],
            42,
        );
        // Discoverable developer transform tools (fill query prefix on Enter).
        for (id, title, subtitle, description, action_prefix, keywords, priority) in [
            (
                101,
                "Base64 编码",
                "填充 `base64 ` 前缀并输入文本进行编码",
                "本地 Base64 编码，不发送网络请求。回车后在输入框中填入 `base64 `。",
                "base64 ",
                &["base64", "b64", "encode", "编码", "开发工具", "kfgj", "bm"][..],
                42,
            ),
            (
                102,
                "Base64 解码",
                "填充 `b64d ` 前缀并输入 Base64 字符串解码",
                "本地 Base64 解码，不发送网络请求。回车后在输入框中填入 `b64d `。",
                "b64d ",
                &[
                    "base64",
                    "b64d",
                    "unbase64",
                    "decode",
                    "解码",
                    "开发工具",
                    "kfgj",
                    "jm",
                ][..],
                41,
            ),
            (
                103,
                "URL 编码",
                "填充 `urlencode ` 前缀进行百分号编码",
                "本地 URL 百分号编码。回车后在输入框中填入 `urlencode `。",
                "urlencode ",
                &[
                    "url",
                    "urlencode",
                    "encode",
                    "编码",
                    "开发工具",
                    "kfgj",
                    "bm",
                ][..],
                40,
            ),
            (
                104,
                "URL 解码",
                "填充 `urldecode ` 前缀还原编码字符串",
                "本地 URL 解码。回车后在输入框中填入 `urldecode `。",
                "urldecode ",
                &[
                    "url",
                    "urldecode",
                    "decode",
                    "解码",
                    "开发工具",
                    "kfgj",
                    "jm",
                ][..],
                39,
            ),
            (
                105,
                "Hex 十六进制编码",
                "填充 `hex ` 前缀将文本转为十六进制",
                "本地十六进制编码（也支持 `unhex ` 解码）。",
                "hex ",
                &["hex", "unhex", "十六进制", "编码", "开发工具", "kfgj", "bm"][..],
                38,
            ),
            (
                106,
                "颜色格式转换",
                "填充 `color ` 前缀转换 HEX / RGB / HSL",
                "示例：`color #ff8800` 或 `颜色 rgb(255,136,0)`。",
                "color ",
                &[
                    "color",
                    "rgb",
                    "hex",
                    "hsl",
                    "颜色",
                    "ys",
                    "开发工具",
                    "kfgj",
                ][..],
                38,
            ),
            (
                107,
                "生成 UUID v4",
                "填充 `uuid` 立即生成随机 UUID",
                "本地生成 UUID v4，按回车 复制结果。",
                "uuid",
                &["uuid", "guid", "id", "随机", "开发工具", "kfgj"][..],
                40,
            ),
            (
                108,
                "时间戳转换",
                "填充 `ts ` 查看当前或转换 Unix 时间戳",
                "示例：`ts` 查看当前时间戳，`ts 1700000000` 转为 UTC 时间。",
                "ts ",
                &[
                    "ts",
                    "timestamp",
                    "unix",
                    "时间戳",
                    "sjc",
                    "开发工具",
                    "kfgj",
                ][..],
                40,
            ),
        ] {
            add(
                &mut commands,
                &mut keyword_table,
                id,
                title,
                subtitle,
                description,
                "开发工具",
                "换",
                5,
                Action::FillQuery(action_prefix.to_owned()),
                keywords,
                priority,
            );
        }
        add(
            &mut commands,
            &mut keyword_table,
            109,
            "JSON 格式化",
            "校验、格式化、压缩、转义与去转义",
            "打开 JSON 格式化页面：粘贴或输入 JSON，可格式化、压缩、校验、转义或去转义，并复制完整结果。",
            "开发工具",
            "J",
            4,
            Action::OpenJsonTool,
            &[
                "json",
                "json 工具",
                "json工具",
                "格式化",
                "校验",
                "转义",
                "去除转义",
                "开发工具",
                "kfgj",
            ],
            55,
        );
        add(
            &mut commands,
            &mut keyword_table,
            110,
            "文本对比",
            "左右对比两段文本，逐行高亮新增与删除",
            "打开文本对比页面：左右粘贴两段文本，逐行查看新增、删除与上下文，并统计变更数量。",
            "开发工具",
            "D",
            4,
            Action::OpenDiffTool,
            &[
                "diff",
                "文本 diff",
                "文本对比",
                "文件 diff",
                "对比",
                "比较",
                "开发工具",
                "kfgj",
            ],
            54,
        );
        add(
            &mut commands,
            &mut keyword_table,
            111,
            "窗口管理",
            "切换窗口并在页面中分屏、最大化或居中",
            "打开窗口管理页面：选择任意已打开窗口后执行最大化、最小化、左右半屏、四分屏与居中。",
            "窗口",
            "窗",
            5,
            Action::OpenWindowsPage,
            &[
                "windows",
                "window manager",
                "窗口管理",
                "窗口",
                "布局",
                "分屏",
                "maximize",
                "max",
                "minimize",
                "restore",
                "center",
                "split",
                "snap",
                "win",
            ],
            50,
        );
        add(
            &mut commands,
            &mut keyword_table,
            112,
            "窗口置顶",
            "将打开 Pipit 前的窗口保持在其它窗口上方",
            "把打开 Pipit 前最后使用的窗口设为始终置顶（TopMost）。在窗口管理页选中具体窗口后，也可以在操作菜单里对任意窗口置顶或取消置顶。",
            "窗口",
            "顶",
            2,
            Action::Layout(0, WindowLayout::Topmost),
            &[
                "窗口置顶",
                "置顶",
                "置顶窗口",
                "topmost",
                "always on top",
                "pin window",
                "on top",
                "zhiding",
                "zdw",
            ],
            62,
        );
        add(
            &mut commands,
            &mut keyword_table,
            113,
            "取消窗口置顶",
            "恢复打开 Pipit 前窗口的普通窗口层级",
            "取消打开 Pipit 前最后使用的窗口的始终置顶状态（取消 TopMost），让它恢复为普通窗口。",
            "窗口",
            "降",
            4,
            Action::Layout(0, WindowLayout::UnpinTopmost),
            &[
                "取消窗口置顶",
                "取消置顶",
                "取消 topmost",
                "untopmost",
                "not topmost",
                "unpin window",
                "normal window",
                "quxiao zhiding",
                "quzd",
            ],
            61,
        );
        Self {
            commands,
            keyword_table,
            apps: Vec::new(),
            files: Vec::new(),
            windows: Vec::new(),
            window_entries: Vec::new(),
            processes: Vec::new(),
            plugin_commands: Vec::new(),
            plugin_prefixes: Vec::new(),
            plugin_settings_cache: std::collections::HashMap::new(),
            clipboard_enabled: false,
            clipboard_page_enabled: true,
            clipboard_entries: Vec::new(),
            pinned_clipboard: Vec::new(),
            quicklinks: QuickLinks::load(),
            developer_tools_enabled: true,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn use_macos_commands(&mut self) {
        self.commands.retain(|c| {
            !matches!(
                c.action,
                Action::Launch(_)
                    | Action::LockWorkstation
                    | Action::OpenRecycleBin
                    | Action::EmptyRecycleBin
                    | Action::SleepSystem
                    | Action::RestartSystem
                    | Action::PowerOffSystem
                    | Action::LogOffUser
            )
        });
        for (id, title, name, path, aliases) in [
            (
                1,
                "打开文本编辑",
                "TextEdit",
                "/System/Applications/TextEdit.app",
                &["textedit", "记事本", "jsb"][..],
            ),
            (
                2,
                "打开访达",
                "Finder",
                "/System/Library/CoreServices/Finder.app",
                &["finder", "文件管理器"][..],
            ),
            (
                4,
                "打开计算器",
                "Calculator",
                "/System/Applications/Calculator.app",
                &["calculator", "calc", "jsq"][..],
            ),
            (
                5,
                "打开终端",
                "Terminal",
                "/System/Applications/Utilities/Terminal.app",
                &["terminal", "shell", "zd"][..],
            ),
            (
                6,
                "打开活动监视器",
                "Activity Monitor",
                "/System/Applications/Utilities/Activity Monitor.app",
                &["activity monitor", "任务管理器"][..],
            ),
        ] {
            add(
                &mut self.commands,
                &mut self.keyword_table,
                id,
                title,
                name,
                path,
                "应用",
                "开",
                3,
                Action::OpenPath(path.into()),
                aliases,
                100 - id as u8,
            );
        }
    }

    pub fn quicklinks(&self) -> &QuickLinks {
        &self.quicklinks
    }

    pub fn save_quicklink(&mut self, link: QuickLink) -> Result<(), String> {
        self.quicklinks.upsert(link)
    }

    pub fn delete_quicklink(&mut self, keyword: &str) -> Result<bool, String> {
        self.quicklinks.remove(keyword)
    }

    #[cfg(test)]
    fn set_quicklinks_for_test(&mut self, links: Vec<QuickLink>) {
        self.quicklinks = QuickLinks::with_entries(links);
    }

    pub fn inventory_counts(&self) -> (usize, usize, usize, usize, usize, usize) {
        let mut file_count = 0usize;
        let mut folder_count = 0usize;
        for f in &self.files {
            if f.item.group == "文件夹" {
                folder_count += 1;
            } else {
                file_count += 1;
            }
        }
        (
            self.apps.len(),
            file_count,
            folder_count,
            self.commands.len(),
            self.plugin_commands.len(),
            self.clipboard_entries.len(),
        )
    }

    #[cfg(test)]
    pub fn set_installed_plugins(&mut self, plugins: Vec<InstalledPlugin>) {
        self.set_installed_plugins_with_cache(plugins, &std::collections::HashMap::new());
    }

    pub fn set_installed_plugins_with_cache(
        &mut self,
        plugins: Vec<InstalledPlugin>,
        cache: &PluginSettingsCache,
    ) {
        self.developer_tools_enabled = plugins
            .iter()
            .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
            .is_some_and(|plugin| plugin.enabled);
        self.plugin_commands.clear();
        self.plugin_prefixes.clear();
        self.plugin_settings_cache.clear();
        let mut next_id = u64::MAX - 50_000;
        for installed in plugins {
            if !installed.enabled {
                continue;
            }
            let package = installed.package;
            let plugin_id = package.id.clone();
            let plugin_name = package.name.clone();
            let (plugin_icon_kind, plugin_icon_text, plugin_accent) = plugin_visual(&package);
            let plugin_settings = cache
                .get(&plugin_id)
                .cloned()
                .unwrap_or_else(|| plugin_setting_defaults(&package));
            self.plugin_settings_cache
                .insert(plugin_id.clone(), plugin_settings.clone());
            for cmd in package.commands {
                next_id = next_id.saturating_sub(1);
                let id = next_id;
                let action = plugin_action_to_action(&plugin_id, &cmd.action, "", &plugin_settings);
                let secondary_actions = cmd
                    .secondary_actions
                    .iter()
                    .map(|sec| {
                        (
                            sec.label.clone(),
                            plugin_action_to_action(&plugin_id, &sec.action, "", &plugin_settings),
                        )
                    })
                    .collect::<Vec<_>>();
                let mut keywords = cmd.keywords;
                keywords.push(plugin_name.clone());
                keywords.push("plugin".to_owned());
                keywords.push("插件".to_owned());
                if let Some(prefix) = &cmd.prefix {
                    keywords.push(prefix.clone());
                    self.plugin_prefixes.push(PluginPrefixEntry {
                        prefix: prefix.clone(),
                        id,
                        plugin_id: plugin_id.clone(),
                        plugin_name: plugin_name.clone(),
                        title: cmd.title.clone(),
                        subtitle: cmd.subtitle.clone(),
                        action: cmd.action.clone(),
                        secondary_actions: cmd
                            .secondary_actions
                            .iter()
                            .map(|sec| (sec.label.clone(), sec.action.clone()))
                            .collect(),
                        icon_kind: plugin_icon_kind.clone(),
                        icon_text: plugin_icon_text.clone(),
                        accent: plugin_accent,
                    });
                }
                let subtitle = if cmd.subtitle.is_empty() {
                    format!("插件 · {plugin_name}")
                } else {
                    format!("{} · {plugin_name}", cmd.subtitle)
                };
                let keyword_refs: Vec<&str> = keywords.iter().map(String::as_str).collect();
                let mut built = Command::new(
                    LauncherItem {
                        id,
                        title: cmd.title,
                        subtitle,
                        description: format!(
                            "来自已安装插件包「{}」({} v{})。",
                            plugin_name, package.id, package.version
                        ),
                        group: "工具".to_owned(),
                        icon_text: plugin_icon_text.clone(),
                        icon_kind: plugin_icon_kind.clone(),
                        accent: plugin_accent,
                        shortcut: cmd.prefix.map(|p| format!("{p} ")).unwrap_or_default(),
                        icon: None,
                        is_header: false,
                    },
                    action,
                    &keyword_refs,
                    &mut self.keyword_table,
                    36,
                );
                built.plugin_id = Some(plugin_id.clone());
                built.secondary_actions = secondary_actions;
                self.plugin_commands.push(built);
            }
        }
        self.prune_keyword_table();
    }

    pub fn set_clipboard_enabled(&mut self, enabled: bool) {
        self.clipboard_enabled = enabled;
        if !enabled {
            self.clipboard_entries.clear();
        }
    }

    pub fn set_clipboard_page_enabled(&mut self, enabled: bool) {
        self.clipboard_page_enabled = enabled;
    }

    pub fn remove_app_path(&mut self, path: &std::path::Path) -> bool {
        let target = path.to_string_lossy();
        let before = self.apps.len() + self.files.len();
        let matches_target = |command: &Command| match &command.action {
            Action::OpenPath(command_path) => {
                command_path.to_string_lossy().eq_ignore_ascii_case(&target)
            }
            _ => false,
        };
        self.apps.retain(|app| !matches_target(app));
        self.files.retain(|file| !matches_target(file));
        before != self.apps.len() + self.files.len()
    }

    pub fn is_clipboard_pinned(&self, sequence: u64) -> bool {
        self.pinned_clipboard.contains(&sequence)
    }

    pub fn set_clipboard_entries(&mut self, entries: Vec<ClipboardEntry>) {
        self.clipboard_entries = entries.into_iter().take(100).collect();
    }

    pub fn pin_clipboard(&mut self, sequence: u64) {
        if !self.pinned_clipboard.contains(&sequence) {
            self.pinned_clipboard.push(sequence);
            self.pinned_clipboard.truncate(20);
        }
    }

    pub fn unpin_clipboard(&mut self, sequence: u64) {
        self.pinned_clipboard.retain(|pinned| *pinned != sequence);
    }

    pub fn remove_clipboard_entry(&mut self, sequence: u64) {
        self.clipboard_entries
            .retain(|entry| entry.sequence != sequence);
        self.unpin_clipboard(sequence);
    }

    pub fn clear_pinned_clipboard(&mut self) {
        self.pinned_clipboard.clear();
    }

    /// 重建/追加结束后丢弃只有 intern 表自己引用的关键词条目（Arc 强引用 == 1），保持表有界。
    fn prune_keyword_table(&mut self) {
        self.keyword_table
            .entries
            .retain(|_, entry| Arc::strong_count(entry) > 1);
    }

    pub fn set_apps(&mut self, mut apps: Vec<AppEntry>) {
        apps.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then(left.id.cmp(&right.id))
        });
        apps.dedup_by(|left, right| {
            left.path
                .to_string_lossy()
                .eq_ignore_ascii_case(&right.path.to_string_lossy())
        });
        #[cfg(target_os = "macos")]
        for command in &mut self.commands {
            if let Action::OpenPath(path) = &command.action
                && command.item.group == "应用"
                && let Some(app) = apps.iter().find(|app| app.path == *path)
            {
                command.item.icon = app.icon.clone();
            }
        }
        self.keyword_table.entries.clear();
        let keyword_table = &mut self.keyword_table;
        self.apps = apps
            .into_iter()
            .map(|app| {
                let label = app
                    .name
                    .chars()
                    .next()
                    .map(|character| character.to_uppercase().collect::<String>())
                    .unwrap_or_else(|| "A".to_owned());
                let mut keywords: Vec<String> =
                    vec!["app".to_owned(), "应用".to_owned(), "程序".to_owned()];
                keywords.extend(app_alias_keywords(&app.name, &app.path));
                let keyword_refs: Vec<&str> = keywords.iter().map(String::as_str).collect();
                Command::new(
                    LauncherItem {
                        id: app.id,
                        title: app.name,
                        subtitle: format!("应用 · {}", app.group),
                        description: format!(
                            "启动已安装应用。快捷方式位于“{}”，Pipit 不会向应用注入代码。",
                            app.group
                        ),
                        group: "应用".to_owned(),
                        icon_text: label,
                        icon_kind: "app".to_owned(),
                        accent: (app.id % 6) as u8,
                        shortcut: String::new(),
                        icon: app.icon,
                        is_header: false,
                    },
                    Action::OpenPath(app.path),
                    &keyword_refs,
                    keyword_table,
                    35,
                )
            })
            .collect();
        self.prune_keyword_table();
    }

    pub fn set_files(&mut self, files: Vec<FileEntry>) {
        let keyword_table = &mut self.keyword_table;
        self.files = files
            .into_iter()
            .map(|file| {
                let context_target = HostContextTarget::new(
                    file.id,
                    &file.path,
                    if file.is_directory {
                        HostContextKind::Folder
                    } else {
                        HostContextKind::File
                    },
                    HOST_SOURCE_FILES,
                );
                let file_search_title = if file.is_directory {
                    file.name.clone()
                } else {
                    file.path
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_else(|| file.name.clone())
                };
                let mut keywords = vec![
                    "file".to_owned(),
                    "文件".to_owned(),
                    file.group.to_lowercase(),
                ];
                if let Some(extension) = file.path.extension() {
                    keywords.push(extension.to_string_lossy().to_lowercase());
                }
                let keyword_refs: Vec<&str> = keywords.iter().map(String::as_str).collect();
                let kind = if file.is_directory {
                    "文件夹"
                } else {
                    "文件"
                };
                let icon_text = if file.is_directory {
                    "夹".to_owned()
                } else {
                    file.name
                        .chars()
                        .next()
                        .map(|character| character.to_uppercase().collect::<String>())
                        .unwrap_or_else(|| "文".to_owned())
                };
                let mut command = Command::new(
                    LauncherItem {
                        id: file.id,
                        title: file.name,
                        subtitle: format!("{kind} · {}", file.group),
                        description: format!("{} · 按回车 打开", file.path.display()),
                        group: if file.is_directory {
                            "文件夹"
                        } else {
                            "文件"
                        }
                        .to_owned(),
                        icon_text,
                        icon_kind: if file.is_directory { "folder" } else { "file" }.to_owned(),
                        accent: (file.id % 6) as u8,
                        shortcut: String::new(),
                        icon: file.icon,
                        is_header: false,
                    },
                    Action::OpenPath(file.path),
                    &keyword_refs,
                    keyword_table,
                    20,
                );
                command.title_search = SearchText::from_text(&file_search_title);
                command.refresh_match_haystack();
                command.context_target = context_target;
                command
            })
            .collect();
        self.prune_keyword_table();
    }

    pub fn append_files(&mut self, files: Vec<FileEntry>) {
        let known = self
            .files
            .iter()
            .map(|command| command.item.id)
            .collect::<std::collections::HashSet<_>>();
        let additions = files
            .into_iter()
            .filter(|file| !known.contains(&file.id))
            .collect::<Vec<_>>();
        for file in additions {
            let context_target = HostContextTarget::new(
                file.id,
                &file.path,
                if file.is_directory {
                    HostContextKind::Folder
                } else {
                    HostContextKind::File
                },
                HOST_SOURCE_FILES,
            );
            let file_search_title = if file.is_directory {
                file.name.clone()
            } else {
                file.path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.name.clone())
            };
            let kind = if file.is_directory {
                "文件夹"
            } else {
                "文件"
            };
            let icon_text = if file.is_directory {
                "夹".to_owned()
            } else {
                file.name
                    .chars()
                    .next()
                    .map(|character| character.to_uppercase().collect::<String>())
                    .unwrap_or_else(|| "文".to_owned())
            };
            let mut keywords = vec![
                "file".to_owned(),
                "文件".to_owned(),
                file.group.to_lowercase(),
            ];
            if let Some(extension) = file.path.extension() {
                keywords.push(extension.to_string_lossy().to_lowercase());
            }
            let keyword_refs: Vec<&str> = keywords.iter().map(String::as_str).collect();
            let mut command = Command::new(
                LauncherItem {
                    id: file.id,
                    title: file.name,
                    subtitle: format!("{kind} · {}", file.group),
                    description: format!("{} · 按回车 打开", file.path.display()),
                    group: if file.is_directory {
                        "文件夹"
                    } else {
                        "文件"
                    }
                    .to_owned(),
                    icon_text,
                    icon_kind: if file.is_directory { "folder" } else { "file" }.to_owned(),
                    accent: (file.id % 6) as u8,
                    shortcut: String::new(),
                    icon: file.icon,
                    is_header: false,
                },
                Action::OpenPath(file.path),
                &keyword_refs,
                &mut self.keyword_table,
                20,
            );
            command.title_search = SearchText::from_text(&file_search_title);
            command.refresh_match_haystack();
            command.context_target = context_target;
            self.files.push(command);
        }
        self.prune_keyword_table();
    }

    pub fn set_windows(&mut self, windows: Vec<WindowEntry>) {
        self.window_entries = windows.iter().take(500).cloned().collect();
        let keyword_table = &mut self.keyword_table;
        self.windows = windows
            .into_iter()
            .take(500)
            .enumerate()
            .map(|(index, window)| {
                let process = window.process_name;
                Command::new(
                    LauncherItem {
                        id: u64::MAX - 10_000 - index as u64,
                        title: window.title,
                        subtitle: format!("切换窗口 · {process}"),
                        description:
                            "将已打开的窗口带到前台；按 Ctrl+K 或右键可执行布局动作，或搜索“窗口管理”进入页面。"
                                .to_owned(),
                        group: "窗口".to_owned(),
                        icon_text: "窗".to_owned(),
                        icon_kind: "window".to_owned(),
                        accent: 5,
                        shortcut: String::new(),
                        icon: None,
                        is_header: false,
                    },
                    Action::FocusWindow(window.hwnd),
                    &["window", process.to_lowercase().as_str()],
                    keyword_table,
                    28,
                )
            })
            .collect();
        self.prune_keyword_table();
    }

    pub fn window_entries(&self) -> &[WindowEntry] {
        &self.window_entries
    }

    pub fn has_windows(&self) -> bool {
        !self.windows.is_empty() || !self.window_entries.is_empty()
    }

    pub fn has_processes(&self) -> bool {
        !self.processes.is_empty()
    }

    pub fn clear_volatile(&mut self) {
        self.windows.clear();
        self.windows.shrink_to_fit();
        self.window_entries.clear();
        self.window_entries.shrink_to_fit();
        self.processes.clear();
        self.processes.shrink_to_fit();
    }

    pub fn clear_windows(&mut self) {
        self.windows.clear();
        self.windows.shrink_to_fit();
        self.window_entries.clear();
        self.window_entries.shrink_to_fit();
    }

    pub fn clear_processes(&mut self) {
        self.processes.clear();
        self.processes.shrink_to_fit();
    }

    pub fn clear_files(&mut self) {
        self.files.clear();
        self.files.shrink_to_fit();
    }

    /// Resolves the host context target attached to a host-owned file/folder
    /// result. Apps, URLs, commands, windows, processes, and plugin results
    /// always return `None`.
    pub fn host_context_target_for(&self, result: &SearchResult) -> Option<HostContextTarget> {
        if result.plugin_id.is_some() {
            return None;
        }
        let Action::OpenPath(path) = &result.action else {
            return None;
        };
        match result.item.group.as_str() {
            "文件" | "文件夹" => {
                let command = self.files.iter().find(|command| {
                    command.item.id == result.item.id
                        && matches!(&command.action, Action::OpenPath(candidate) if candidate == path)
                })?;
                let target = command.context_target.as_ref()?;
                (target.result_key == result.item.id && path.to_str() == Some(target.path.as_str()))
                    .then(|| target.clone())
            }
            "路径" => {
                if result.item.id != u64::MAX - 31
                    || result.telemetry_id.as_deref() != Some("builtin.files")
                {
                    return None;
                }
                let kind = if path.is_dir() {
                    HostContextKind::Folder
                } else if path.is_file() {
                    HostContextKind::File
                } else {
                    return None;
                };
                HostContextTarget::new(result.item.id, path, kind, HOST_SOURCE_PATH)
            }
            "文件内容" => {
                if result.telemetry_id.is_some() || !path.is_file() {
                    return None;
                }
                HostContextTarget::new(
                    result.item.id,
                    path,
                    HostContextKind::File,
                    HOST_SOURCE_FILES,
                )
            }
            _ => None,
        }
    }

    pub fn clear_apps(&mut self) {
        self.apps.clear();
        self.apps.shrink_to_fit();
    }

    pub fn set_processes(&mut self, processes: Vec<ProcessEntry>) {
        let keyword_table = &mut self.keyword_table;
        self.processes = processes
            .into_iter()
            .take(300)
            .enumerate()
            .map(|(index, process)| {
                let process_search_name = Self::executable_search_stem(&process.name).to_owned();
                let process_keyword = process_search_name.to_lowercase();
                let pid_keyword = process.pid.to_string();
                let keywords: [&str; 6] = [
                    "process",
                    "kill",
                    "进程",
                    "结束",
                    &process_keyword,
                    &pid_keyword,
                ];
                let mut command = Command::new(
                LauncherItem {
                    id: u64::MAX - 20_000 - index as u64,
                    title: process.name.clone(),
                    subtitle: format!("进程 · PID {}", process.pid),
                    description: "强制结束所选进程。执行前会显示原生确认框；Pipit 自身与系统关键 PID 会被拒绝。".to_owned(),
                    group: "进程".to_owned(),
                    icon_text: process
                        .name
                        .chars()
                        .next()
                        .map(|character| character.to_uppercase().collect::<String>())
                        .unwrap_or_else(|| "进".to_owned()),
                    icon_kind: "process".to_owned(),
                    accent: 1,
                    shortcut: String::new(),
                    icon: None,
                    is_header: false,
                },
                Action::TerminateProcess {
                    pid: process.pid,
                    name: process.name.clone(),
                },
                &keywords,
                keyword_table,
                18,
                );
                command.title_search = SearchText::from_text(&process_search_name);
                command.refresh_match_haystack();
                command
            })
            .collect();
        self.prune_keyword_table();
    }

    fn executable_search_stem(name: &str) -> &str {
        if name.len() > 4
            && name
                .get(name.len() - 4..)
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe"))
        {
            &name[..name.len() - 4]
        } else {
            name
        }
    }

    #[cfg(test)]
    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        self.search_with_settings(query, &Frecency::default(), &AppSettings::default())
    }

    pub fn search_with_settings(
        &self,
        query: &str,
        frecency: &Frecency,
        settings: &AppSettings,
    ) -> Vec<SearchResult> {
        self.search_with_source_policy(query, frecency, settings, CatalogSourcePolicy::ALL)
    }

    pub fn search_with_source_policy(
        &self,
        query: &str,
        frecency: &Frecency,
        settings: &AppSettings,
        policy: CatalogSourcePolicy,
    ) -> Vec<SearchResult> {
        // 保留原始形态：FillQuery 前缀靠尾空格区分「已填充、等待参数」与
        // 「用户正在搜索这个词」，一旦 trim 掉就再也分不出来。
        let raw_query = query;
        let query = query.trim();
        // K7′：剪贴板未启用时，剪贴板关键词族按 0 结果处理，不回落通用搜索，
        // 也不产生任何「开启剪贴板历史」引导条目（完整标题仍可检索到命令）。
        if !self.clipboard_enabled && is_clipboard_keyword(query) {
            return Vec::new();
        }
        if query.eq_ignore_ascii_case("about") || query == "关于" || query == "版本" {
            return vec![about_result()];
        }
        if let Some(result) = direct_target_result(query) {
            return vec![result];
        }
        if let Some(results) = self.plugin_prefix_search(query) {
            return results;
        }
        if settings.plugins.web_search
            && let Some(web) = parse_web_tool_query(query)
        {
            if web.argument.is_empty() {
                return vec![web_tool_guide_result(&web)];
            }
            return vec![web_tool_search_result(&web)];
        }
        if settings.plugins.web_search {
            if let Some(results) = self.quicklink_search(query) {
                return results;
            }
            if let Some(result) = prefixed_web_search(query) {
                return vec![result];
            }
        }
        if self.clipboard_enabled
            && let Some(results) = self.clipboard_prefix_search(query)
        {
            return results;
        }
        if let Some(results) =
            self.window_process_prefix_search_with_settings(query, settings, policy)
        {
            return results;
        }

        let terms = query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let has_frecency = !frecency.is_empty();
        if terms.is_empty() {
            let mut results = self
                .commands
                .iter()
                .filter(|command| self.command_allowed_in_search(command, settings))
                .chain(
                    self.apps
                        .iter()
                        .filter(|_| settings.plugins.apps && policy.apps),
                )
                .filter(|command| !matches!(command.action, Action::Layout(..)))
                .filter(|command| self.command_visible(command))
                .map(|command| {
                    let score = i32::from(command.priority)
                        + if has_frecency {
                            frecency
                                .score(command.item.id)
                                .clamp(0, i64::from(i32::MAX)) as i32
                        } else {
                            0
                        };
                    (score, command)
                })
                .collect::<Vec<_>>();
            results.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then(left.1.item.id.cmp(&right.1.item.id))
            });
            return results
                .into_iter()
                .map(|(_, command)| command.to_search_result())
                .collect();
        }

        let awaiting_fill = self.awaiting_fill_query(raw_query);
        let query_terms = terms
            .iter()
            .map(|term| QueryTerm::new(term.as_str()))
            .collect::<Vec<_>>();
        let priority = &settings.match_priority;
        let rule_count = priority.len() as i32;
        // 规则 detail 的最大值是 KeywordExact 的 120。
        const MAX_RULE_DETAIL: i64 = 120;
        let term_max = i64::from(rule_count) * i64::from(RULE_TIER) + MAX_RULE_DETAIL;
        // 有界 Top-K：堆顶是当前保留的前 MAX_RESULTS 项中最差的一项。
        // 堆满后，后续条目在规则循环中一旦上界无法超过堆顶即可提前退出，
        // 不必继续跑低优先级规则（低优先级规则的分差远大于 detail 波动）。
        let mut heap: BinaryHeap<RankedMatch<'_>> = BinaryHeap::with_capacity(MAX_RESULTS + 1);
        let mut entry_order: u32 = 0;
        for command in self
            .commands
            .iter()
            .filter(|command| self.command_allowed_in_search(command, settings))
            .chain(
                self.apps
                    .iter()
                    .filter(|_| settings.plugins.apps && policy.apps),
            )
            .chain(self.plugin_commands.iter())
            .chain(
                self.files
                    .iter()
                    .filter(|_| settings.plugins.files && policy.files),
            )
            .chain(
                self.windows
                    .iter()
                    .filter(|_| settings.plugins.windows && policy.windows),
            )
            .chain(
                self.processes
                    .iter()
                    .filter(|_| settings.plugins.processes && policy.processes),
            )
        {
            let order = entry_order;
            entry_order = entry_order.wrapping_add(1);
            if !self.command_visible(command) {
                continue;
            }
            if awaiting_fill && matches!(command.action, Action::FillQuery(_)) {
                continue;
            }
            let mut score = i32::from(command.priority)
                + if has_frecency {
                    frecency.search_boost(command.item.id)
                } else {
                    0
                };
            let mut matched = true;
            for (term_index, term) in query_terms.iter().enumerate() {
                let remaining_terms = (query_terms.len() - 1 - term_index) as i64;
                let remaining_max = remaining_terms * term_max;
                let mut term_matched = false;
                // 每条规则的分差至少为 RULE_TIER，而 detail 振幅小于 RULE_TIER，
                // 因此“从哪个规则位置开始上界已无法超过堆顶”可以直接算出，
                // 不必在每个规则位置重复检查截断。
                let mut prune_from = priority.len();
                if heap.len() == MAX_RESULTS {
                    let worst = heap.peek().expect("ranked heap is full");
                    let worst_score = i64::from(worst.score);
                    let needed = worst_score - remaining_max - i64::from(score);
                    let tier = i64::from(RULE_TIER);
                    let quotient = needed.div_euclid(tier);
                    if quotient > i64::from(rule_count) {
                        prune_from = 0;
                    } else if quotient >= 1 {
                        let position = (rule_count - quotient as i32) as usize;
                        let upper = i64::from(score)
                            + i64::from(rule_count - position as i32) * tier
                            + rule_max_detail(command, priority[position])
                            + remaining_max;
                        let cannot_beat = upper < worst_score
                            || (upper == worst_score
                                && (command.item.id > worst.command.item.id
                                    || (command.item.id == worst.command.item.id
                                        && order > worst.order)));
                        prune_from = if cannot_beat { position } else { position + 1 };
                    }
                }
                // 只检查 `prune_from` 之前的规则，并且按需对高/低优先级字段做
                // `contains` 预过滤：高优先级字段里没有该查询项时跳过所有
                // Exact..WordInitials 规则，低优先级字段里没有时跳过剩余规则。
                let high_len = command.match_high_len as usize;
                let mut high_contains: Option<bool> = None;
                let mut low_contains: Option<bool> = None;
                for (position, rule) in priority.iter().take(prune_from).enumerate() {
                    let contains = if rule_covered_by_high_haystack(*rule, term.short_latin) {
                        *high_contains.get_or_insert_with(|| {
                            term.haystack_contains(&command.match_haystack[..high_len])
                        })
                    } else {
                        *low_contains.get_or_insert_with(|| {
                            term.haystack_contains(&command.match_haystack[high_len..])
                        })
                    };
                    if !contains {
                        continue;
                    }
                    if let Some(detail) = match_rule_detail(command, *rule, term) {
                        score += (rule_count - position as i32)
                            .saturating_mul(RULE_TIER)
                            .saturating_add(detail);
                        term_matched = true;
                        break;
                    }
                }
                if !term_matched {
                    #[cfg(debug_assertions)]
                    if prune_from == priority.len() {
                        debug_assert!(
                            match_priority_score(command, term, priority).is_none(),
                            "match haystack rejected a matching term {:?} for {:?}",
                            term.text,
                            command.item.title
                        );
                    }
                    matched = false;
                    break;
                }
            }
            if !matched {
                continue;
            }
            if matches!(command.action, Action::FocusWindow(_)) {
                score -= WINDOW_DEMOTION;
            } else if matches!(command.action, Action::TerminateProcess { .. }) {
                score -= PROCESS_DEMOTION;
            }
            let candidate = RankedMatch {
                score,
                order,
                command,
            };
            if heap.len() < MAX_RESULTS {
                heap.push(candidate);
            } else {
                let worst = heap.peek().expect("ranked heap is full");
                if stage1_order(&candidate, worst) == Ordering::Less {
                    heap.pop();
                    heap.push(candidate);
                }
            }
        }

        // 只保留第一段排序（分数降序、id 升序、原始顺序）的前 MAX_RESULTS 项，
        // 只对保留项克隆 SearchResult，避免对全部命中项克隆和全量排序。
        let mut matches = heap.into_vec();
        matches.sort_by(stage1_order);
        let mut signed = matches
            .into_iter()
            .map(|ranked| {
                (
                    i64::from(ranked.score)
                        + rank_adjust(ranked.command)
                        + quality_bonus(ranked.command),
                    ranked.command,
                )
            })
            .collect::<Vec<_>>();
        signed.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then(left.1.item.id.cmp(&right.1.item.id))
        });
        let mut results = signed
            .into_iter()
            .map(|(_, command)| command.to_search_result())
            .collect::<Vec<_>>();
        if results.is_empty()
            && let Some(prefix) = self.awaiting_fill_query_prefix(raw_query)
        {
            results.push(fill_query_hint_result(&prefix));
        }
        if self.clipboard_enabled && query.chars().count() >= 2 {
            results.extend(self.clipboard_results(query, 5, true));
            results.truncate(MAX_RESULTS);
        }
        results
    }

    #[cfg(test)]
    pub fn home_suggestions(&self, frecency: &Frecency) -> Vec<SearchResult> {
        self.home_suggestions_with_settings(frecency, &AppSettings::default())
    }

    pub fn home_suggestions_with_settings(
        &self,
        frecency: &Frecency,
        settings: &AppSettings,
    ) -> Vec<SearchResult> {
        let limit = settings
            .suggestions
            .limit
            .clamp(MIN_SUGGESTION_LIMIT, MAX_SUGGESTION_LIMIT);
        let has_frecency = !frecency.is_empty();

        let mut scored = Vec::new();
        if settings.plugins.apps && settings.suggestions.installed_apps {
            for (app_index, app) in self
                .apps
                .iter()
                .filter(|app| (has_frecency && frecency.has(app.item.id)) || app.home_curated)
                .enumerate()
            {
                let used = has_frecency && frecency.has(app.item.id);
                if !self.command_visible(app) || (!used && app.low_value_home) {
                    continue;
                }
                scored.push((
                    (
                        u8::from(used) + 1,
                        600 + if has_frecency {
                            frecency.score(app.item.id)
                        } else {
                            0
                        },
                        1_i64,
                        -(app_index as i32),
                    ),
                    app,
                ));
            }
        }
        for (command_index, command) in self.commands.iter().enumerate() {
            if matches!(&command.action, Action::Layout(..))
                || !self.command_visible(command)
                || !self.command_allowed_in_search(command, settings)
                || !command_allowed_in_home(command, settings)
            {
                continue;
            }
            let used = has_frecency && frecency.has(command.item.id);
            let launchable = match &command.action {
                Action::Launch(_) | Action::OpenPath(_) | Action::OpenUri(_) => 1_u8,
                _ => 0_u8,
            };
            scored.push((
                (
                    u8::from(used) + 1,
                    i64::from(command.priority) * 5
                        + if has_frecency {
                            frecency.score(command.item.id)
                        } else {
                            0
                        },
                    i64::from(launchable),
                    -(command_index as i32),
                ),
                command,
            ));
        }
        if settings.plugins.files
            && settings.suggestions.recent_files
            && settings.default_search_enabled(crate::settings::DEFAULT_SEARCH_SOURCE_FILES)
        {
            for (file_index, file) in self.files.iter().take(10).enumerate() {
                let used = has_frecency && frecency.has(file.item.id);
                scored.push((
                    (
                        u8::from(used) + 1,
                        180 + if has_frecency {
                            frecency.score(file.item.id)
                        } else {
                            0
                        },
                        1_i64,
                        -(file_index as i32),
                    ),
                    file,
                ));
            }
        }
        scored.sort_by(|left, right| {
            right
                .0
                .0
                .cmp(&left.0.0)
                .then(right.0.1.cmp(&left.0.1))
                .then(right.0.2.cmp(&left.0.2))
                .then(right.0.3.cmp(&left.0.3))
        });
        let mut results = scored
            .into_iter()
            .take(limit)
            .map(|(_, command)| command.to_search_result())
            .collect::<Vec<_>>();
        if self.clipboard_enabled && settings.suggestions.clipboard && results.len() < limit {
            let remaining = limit - results.len();
            results.extend(self.clipboard_results("", remaining.min(5), true));
        }
        results
    }

    /// Empty-query listing for an explicitly chosen scope.
    ///
    /// Unlike home suggestions (which are capped and curated for the default
    /// landing view), this returns every visible entry so tabs such as
    /// 「软件设置」 or 「文件」 show their complete contents before typing.
    pub fn browse_with_settings(&self, settings: &AppSettings) -> Vec<SearchResult> {
        self.browse_with_source_policy(settings, CatalogSourcePolicy::ALL)
    }

    pub fn browse_with_source_policy(
        &self,
        settings: &AppSettings,
        policy: CatalogSourcePolicy,
    ) -> Vec<SearchResult> {
        fn push<'a>(entries: &mut Vec<(u8, u64, &'a Command)>, priority: u8, command: &'a Command) {
            if matches!(command.action, Action::Layout(..)) {
                return;
            }
            entries.push((priority, command.item.id, command));
        }
        let mut entries: Vec<(u8, u64, &Command)> = Vec::new();
        for command in self
            .commands
            .iter()
            .filter(|command| self.command_allowed_in_search(command, settings))
            .filter(|command| self.command_visible(command))
        {
            push(&mut entries, command.priority, command);
        }
        if settings.plugins.apps && policy.apps {
            for command in self
                .apps
                .iter()
                .filter(|command| self.command_visible(command))
            {
                push(&mut entries, command.priority, command);
            }
        }
        for command in &self.plugin_commands {
            push(&mut entries, command.priority, command);
        }
        if settings.plugins.files && policy.files {
            for command in self
                .files
                .iter()
                .filter(|command| self.command_visible(command))
            {
                push(&mut entries, command.priority, command);
            }
        }
        if settings.plugins.windows && policy.windows {
            for command in &self.windows {
                push(&mut entries, command.priority, command);
            }
        }
        if settings.plugins.processes && policy.processes {
            for command in &self.processes {
                push(&mut entries, command.priority, command);
            }
        }
        entries.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
        entries
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(_, _, command)| command.to_search_result())
            .collect()
    }

    fn command_allowed_in_search(&self, command: &Command, settings: &AppSettings) -> bool {
        if matches!(
            command.action,
            Action::OpenSettings
                | Action::OpenMonitor
                | Action::ShowAbout
                | Action::EnableClipboard
                | Action::EnableClipboardPersistent
                | Action::DisableClipboard
                | Action::ClearClipboard
                | Action::ClearPinnedClipboard
        ) {
            return true;
        }
        match command.group_kind {
            GroupKind::Application => settings.plugins.apps,
            GroupKind::System | GroupKind::Folder => settings.plugins.system,
            GroupKind::QuickLink => settings.plugins.web_search,
            GroupKind::DevTools => self.developer_tools_enabled,
            GroupKind::Window => settings.plugins.windows,
            // 系统设置页面由 system-tools 插件提供，主机目录不再内置该分组。
            GroupKind::SystemSettings | GroupKind::Other => true,
        }
    }

    fn command_visible(&self, command: &Command) -> bool {
        match &command.action {
            Action::OpenClipboardPage => self.clipboard_enabled && self.clipboard_page_enabled,
            Action::EnableClipboard | Action::EnableClipboardPersistent => !self.clipboard_enabled,
            Action::DisableClipboard | Action::ClearClipboard => self.clipboard_enabled,
            Action::ClearPinnedClipboard => {
                self.clipboard_enabled && !self.pinned_clipboard.is_empty()
            }
            _ => true,
        }
    }

    /// 回车填充前缀后，所有 FillQuery 工具项都应隐藏。
    ///
    /// 不能只隐藏「前缀恰好等于查询」的那一条：同族工具的关键词互相重叠
    /// （`base64 ` 会命中前缀为 `b64d ` 的「Base64 解码」），只隐藏一条会
    /// 让列表里继续残留工具项，用户仍会按回车又填一次前缀，陷入死循环。
    ///
    /// 判定用未经 trim 的原始查询：只有带尾空格才表示「已填充、等待参数」；
    /// 不带空格说明用户正在搜这个词本身，此时工具项必须可见。
    fn awaiting_fill_query(&self, raw_query: &str) -> bool {
        self.commands
            .iter()
            .chain(self.plugin_commands.iter())
            .any(|command| match &command.action {
                Action::FillQuery(prefix) => raw_query == prefix,
                _ => false,
            })
    }

    /// 查询正好停在某个 FillQuery 前缀上、但还没带参数时，返回该前缀，
    /// 用于给出一条「继续输入参数」的提示而不是空白列表。
    fn awaiting_fill_query_prefix(&self, raw_query: &str) -> Option<String> {
        self.commands
            .iter()
            .chain(self.plugin_commands.iter())
            .find_map(|command| match &command.action {
                Action::FillQuery(prefix) if raw_query == prefix => Some(prefix.clone()),
                _ => None,
            })
    }

    fn plugin_prefix_search(&self, query: &str) -> Option<Vec<SearchResult>> {
        if self.plugin_prefixes.is_empty() {
            return None;
        }
        let trimmed = query.trim();
        let (prefix, arg) = trimmed.split_once(char::is_whitespace)?;
        let prefix_lower = prefix.to_ascii_lowercase();
        let arg = arg.trim();
        if arg.is_empty() {
            return None;
        }
        let results: Vec<SearchResult> = self
            .plugin_prefixes
            .iter()
            .filter(|entry| entry.prefix == prefix_lower)
            .map(|entry| {
                let empty = std::collections::HashMap::new();
                let plugin_settings = self
                    .plugin_settings_cache
                    .get(&entry.plugin_id)
                    .unwrap_or(&empty);
                let subtitle = if entry.subtitle.is_empty() {
                    format!("插件 · {} · 参数: {arg}", entry.plugin_name)
                } else {
                    format!("{} · 参数: {arg}", entry.subtitle)
                };
                let secondary_actions = entry
                    .secondary_actions
                    .iter()
                    .map(|(label, spec)| {
                        (
                            label.clone(),
                            plugin_action_to_action(&entry.plugin_id, spec, arg, plugin_settings),
                        )
                    })
                    .collect();
                SearchResult {
                    item: LauncherItem {
                        id: entry.id,
                        title: format!("{} · {arg}", entry.title),
                        subtitle,
                        description: format!("来自已安装插件「{}」。", entry.plugin_name),
                        group: "工具".to_owned(),
                        icon_text: entry.icon_text.clone(),
                        icon_kind: entry.icon_kind.clone(),
                        accent: entry.accent,
                        shortcut: entry.prefix.clone(),
                        icon: None,
                        is_header: false,
                    },
                    action: plugin_action_to_action(
                        &entry.plugin_id,
                        &entry.action,
                        arg,
                        plugin_settings,
                    ),
                    plugin_id: Some(entry.plugin_id.clone()),
                    telemetry_id: None,
                    secondary_actions,
                }
            })
            .collect();
        (!results.is_empty()).then_some(results)
    }

    fn clipboard_prefix_search(&self, query: &str) -> Option<Vec<SearchResult>> {
        if !self.clipboard_enabled {
            return None;
        }
        let trimmed = query.trim();
        let lower = trimmed.to_lowercase();
        let exact_keyword = is_clipboard_keyword(trimmed);
        let filter = if exact_keyword {
            ""
        } else {
            let rest = lower
                .strip_prefix("clip ")
                .or_else(|| lower.strip_prefix("clipboard "))
                .or_else(|| lower.strip_prefix("jqb "))
                .or_else(|| lower.strip_prefix("jtb "))
                .or_else(|| trimmed.strip_prefix("剪贴板 "))
                .or_else(|| trimmed.strip_prefix("剪切板 "))
                .or_else(|| trimmed.strip_prefix("剪切 "))?;
            rest.trim()
        };
        let mut results = Vec::new();
        if !exact_keyword
            && !lower.starts_with("clip ")
            && !lower.starts_with("clipboard ")
            && !lower.starts_with("jqb ")
            && !lower.starts_with("jtb ")
            && !trimmed.starts_with("剪贴板 ")
            && !trimmed.starts_with("剪切板 ")
            && !trimmed.starts_with("剪切 ")
        {
            return None;
        }
        // A bare clipboard keyword lists the newest history directly below the
        // search box (fixed first, newest to oldest, text and images). The
        // clipboard tab shows the same history inline with rich rows; the
        // legacy page command simply selects that tab.
        let limit = if exact_keyword { 20 } else { 100 };
        // `clip <filter>` keeps its old behavior: text only. Only the bare
        // keyword (no filter) lists image entries among the newest history.
        let include_images = exact_keyword;
        results.extend(self.clipboard_results(filter, limit, include_images));
        (!results.is_empty()).then_some(results)
    }

    /// Filtered clipboard history rows for the inline 剪贴板 scope tab.
    /// Mirrors page-model filtering (text terms, images for bare query or
    /// `图片`/`img` keyword), sorted pinned first then newest.
    pub fn clipboard_history_results(&self, filter: &str, limit: usize) -> Vec<SearchResult> {
        if !self.clipboard_enabled {
            return Vec::new();
        }
        let include_images = filter_allows_images(filter);
        self.clipboard_results(filter, limit, include_images)
    }

    fn clipboard_results(
        &self,
        filter: &str,
        limit: usize,
        include_images: bool,
    ) -> Vec<SearchResult> {
        let terms = filter_terms(filter);
        let include_images = include_images && filter_allows_images(filter);
        let mut results = self
            .clipboard_entries
            .iter()
            .filter(|entry| clipboard_entry_matches(entry, &terms, include_images))
            .map(|entry| (entry, self.pinned_clipboard.contains(&entry.sequence)))
            .collect::<Vec<_>>();
        results.sort_by_key(|(entry, pinned)| (!*pinned, std::cmp::Reverse(entry.sequence)));
        results
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(index, (entry, pinned))| clipboard_result(entry, index, pinned))
            .collect()
    }

    fn window_process_prefix_search_with_settings(
        &self,
        query: &str,
        settings: &AppSettings,
        policy: CatalogSourcePolicy,
    ) -> Option<Vec<SearchResult>> {
        let trimmed = query.trim();
        let lower = trimmed.to_lowercase();
        let (commands, filter, sort_by_match) = if let Some(rest) = lower.strip_prefix("win ") {
            if !settings.plugins.windows || !policy.windows {
                return None;
            }
            (&self.windows, rest.trim(), false)
        } else if let Some(rest) = trimmed.strip_prefix("窗口 ") {
            if !settings.plugins.windows || !policy.windows {
                return None;
            }
            (&self.windows, rest.trim(), false)
        } else if lower == "kill" || lower == "process" {
            if !settings.plugins.processes || !policy.processes {
                return None;
            }
            (&self.processes, "", true)
        } else if let Some(rest) = lower.strip_prefix("kill ") {
            if !settings.plugins.processes || !policy.processes {
                return None;
            }
            (&self.processes, rest.trim(), true)
        } else {
            if !settings.plugins.processes || !policy.processes {
                return None;
            }
            let rest = lower.strip_prefix("process ")?;
            (&self.processes, rest.trim(), true)
        };
        let filter = filter.to_lowercase();
        let mut ranked: Vec<(i32, &Command)> = commands
            .iter()
            .filter(|command| !matches!(command.action, Action::Layout(..)))
            .filter_map(|command| {
                let score = if filter.is_empty() {
                    0
                } else if sort_by_match {
                    // Process names get the crate's exact/prefix/token ranking
                    // instead of a plain substring test.
                    pipit_processes::match_process(&command.item.title, &filter)?
                } else if command.title_lower.contains(&filter)
                    || command
                        .keywords
                        .iter()
                        .any(|keyword| keyword.text.contains(&filter))
                {
                    0
                } else {
                    return None;
                };
                Some((score, command))
            })
            .collect();
        if sort_by_match {
            ranked.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then(left.1.item.id.cmp(&right.1.item.id))
            });
        }
        Some(
            ranked
                .into_iter()
                .take(80)
                .map(|(_, command)| SearchResult {
                    item: command.item.clone(),
                    action: command.action.clone(),
                    plugin_id: None,
                    telemetry_id: command.telemetry_id.clone(),
                    secondary_actions: Vec::new(),
                })
                .collect(),
        )
    }

    fn quicklink_search(&self, query: &str) -> Option<Vec<SearchResult>> {
        let trimmed = query.trim();
        if let Some((keyword, argument)) = trimmed.split_once(char::is_whitespace)
            && let Some(result) = self.keyword_quicklink_result(keyword, argument.trim())
        {
            return Some(vec![result]);
        }
        if let Some(result) = self.keyword_quicklink_result(trimmed, "") {
            return Some(vec![result]);
        }
        match quicklinks::parse_link_command(query)? {
            LinkCommand::List => Some(self.quicklink_results("")),
            LinkCommand::Edit => self.quicklinks.path().map(|path| {
                vec![SearchResult {
                    item: LauncherItem {
                        id: u64::MAX - 4,
                        title: "打开快捷链接配置文件".to_owned(),
                        subtitle: path.display().to_string(),
                        description: "编辑 quicklinks.tsv 后重新打开 Pipit 即可载入；每行格式为 keyword<TAB>title<TAB>https://...{query}。".to_owned(),
                        group: "快捷链接".to_owned(),
                        icon_text: "链".to_owned(),
                        icon_kind: "link".to_owned(),
                        accent: 4,
                        shortcut: String::new(),
                        icon: None,
                        is_header: false,
                    },
                    action: Action::OpenQuickLinksFile,
                    plugin_id: None,
                    telemetry_id: Some("builtin.web".to_owned()),
                    secondary_actions: Vec::new(),
                }]
            }),
            LinkCommand::Add {
                keyword,
                title,
                url_template,
            } => Some(vec![SearchResult {
                item: LauncherItem {
                    id: u64::MAX - 5,
                    title: format!("保存快捷链接 {keyword}"),
                    subtitle: format!("写入 {QUICKLINKS_FILE_PATH}"),
                    description: "将当前关键词和 URL 模板保存为个人快捷链接。关键词仅允许英文字母、数字、下划线和连字符。".to_owned(),
                    group: "快捷链接".to_owned(),
                    icon_text: "链".to_owned(),
                    icon_kind: "link".to_owned(),
                    accent: 4,
                    shortcut: "保存".to_owned(),
                    icon: None,
                    is_header: false,
                },
                action: Action::QuickLinkAdd {
                    keyword,
                    title,
                    url_template,
                },
                plugin_id: None,
                telemetry_id: Some("builtin.web".to_owned()),
                secondary_actions: Vec::new(),
            }]),
            LinkCommand::Remove(keyword) => {
                let exists = self
                    .quicklinks
                    .entries()
                    .iter()
                    .any(|link| link.keyword == keyword);
                exists.then(|| {
                    vec![SearchResult {
                        item: LauncherItem {
                            id: u64::MAX - 6,
                            title: format!("删除快捷链接 {keyword}"),
                            subtitle: "从 quicklinks.tsv 中移除".to_owned(),
                            description: "删除后可用 link add 重新添加。".to_owned(),
                            group: "快捷链接".to_owned(),
                            icon_text: "删".to_owned(),
                            icon_kind: "link".to_owned(),
                            accent: 1,
                            shortcut: "删除".to_owned(),
                            icon: None,
                            is_header: false,
                        },
                        action: Action::QuickLinkRemove(keyword),
                        plugin_id: None,
                        telemetry_id: Some("builtin.web".to_owned()),
                        secondary_actions: Vec::new(),
                    }]
                })
            }
        }
    }

    fn quicklink_results(&self, filter: &str) -> Vec<SearchResult> {
        let filter = filter.to_lowercase();
        self.quicklinks
            .entries()
            .iter()
            .filter(|link| {
                filter.is_empty()
                    || link.keyword.to_lowercase().contains(&filter)
                    || link.title.to_lowercase().contains(&filter)
            })
            .enumerate()
            .map(|(index, link)| quicklink_result(link, "", index))
            .chain(std::iter::once(SearchResult {
                item: LauncherItem {
                    id: u64::MAX - 7,
                    title: "编辑快捷链接".to_owned(),
                    subtitle: "打开 quicklinks.tsv".to_owned(),
                    description: "快捷链接保存在本地文本文件中，不需要账号或网络。".to_owned(),
                    group: "快捷链接".to_owned(),
                    icon_text: "+".to_owned(),
                    icon_kind: "link".to_owned(),
                    accent: 0,
                    shortcut: String::new(),
                    icon: None,
                    is_header: false,
                },
                action: self
                    .quicklinks
                    .path()
                    .map_or(Action::ConfirmQuit, |_| Action::OpenQuickLinksFile),
                plugin_id: None,
                telemetry_id: Some("builtin.web".to_owned()),
                secondary_actions: Vec::new(),
            }))
            .collect()
    }

    fn keyword_quicklink_result(&self, word: &str, argument: &str) -> Option<SearchResult> {
        self.quicklinks
            .entries()
            .iter()
            .find(|link| link.keyword.eq_ignore_ascii_case(word))
            .map(|link| quicklink_result(link, argument, 0))
    }
}

#[derive(Clone, Copy)]
struct QueryTerm<'a> {
    text: &'a str,
    short_latin: bool,
}

impl<'a> QueryTerm<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            short_latin: is_short_latin_term(text),
        }
    }

    fn haystack_contains(&self, haystack: &str) -> bool {
        contains_latin_term(haystack, self.text)
    }
}

/// 该规则是否只依赖 `match_haystack[..match_high_len]` 覆盖的字段。
/// Substring / Keyword 的短拉丁分支改查索引字段（低优先级半段），
/// 非短拉丁分支查标题/原始关键词（高优先级半段）。
fn rule_covered_by_high_haystack(rule: MatchPriorityRule, short_latin: bool) -> bool {
    match rule {
        MatchPriorityRule::Exact
        | MatchPriorityRule::KeywordExact
        | MatchPriorityRule::PinyinFull
        | MatchPriorityRule::PinyinInitials
        | MatchPriorityRule::Prefix
        | MatchPriorityRule::WordInitials => true,
        MatchPriorityRule::Substring | MatchPriorityRule::Keyword => !short_latin,
        MatchPriorityRule::Context => false,
    }
}

/// 单条规则可能给出的最大 detail 值，用于 Top-K 上界剪枝。
fn rule_max_detail(command: &Command, rule: MatchPriorityRule) -> i64 {
    match rule {
        MatchPriorityRule::KeywordExact => 120,
        MatchPriorityRule::Prefix | MatchPriorityRule::Substring => {
            i64::from(command.title_length_score)
        }
        MatchPriorityRule::Keyword => 80,
        _ => 100,
    }
}

#[derive(Clone, Copy)]
struct RankedMatch<'a> {
    score: i32,
    order: u32,
    command: &'a Command,
}

/// 第一段排序：分数降序、id 升序、原始顺序升序；返回值 `Less` 表示左边更优。
fn stage1_order(left: &RankedMatch<'_>, right: &RankedMatch<'_>) -> Ordering {
    right
        .score
        .cmp(&left.score)
        .then(left.command.item.id.cmp(&right.command.item.id))
        .then(left.order.cmp(&right.order))
}

impl PartialEq for RankedMatch<'_> {
    fn eq(&self, other: &Self) -> bool {
        stage1_order(self, other) == Ordering::Equal
    }
}

impl Eq for RankedMatch<'_> {}

impl PartialOrd for RankedMatch<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedMatch<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        // 越差的一项 `stage1_order` 越大，因此最差项位于最大堆堆顶，
        // 供有界 Top-K 淘汰和上界剪枝使用。
        stage1_order(self, other)
    }
}

#[cfg(debug_assertions)]
fn match_priority_score(
    command: &Command,
    term: &QueryTerm<'_>,
    priority: &[MatchPriorityRule],
) -> Option<i32> {
    let count = priority.len() as i32;
    for (position, rule) in priority.iter().enumerate() {
        if let Some(detail) = match_rule_detail(command, *rule, term) {
            return Some(
                (count - position as i32)
                    .saturating_mul(RULE_TIER)
                    .saturating_add(detail),
            );
        }
    }
    None
}

fn match_rule_detail(
    command: &Command,
    rule: MatchPriorityRule,
    term: &QueryTerm<'_>,
) -> Option<i32> {
    let term_text = term.text;
    match rule {
        MatchPriorityRule::Exact => (command.title_lower == term_text).then_some(100),
        MatchPriorityRule::KeywordExact => command
            .keywords
            .iter()
            .any(|keyword| keyword.text == term_text)
            .then_some(120),
        MatchPriorityRule::PinyinFull => command.title_search.pinyin_match_detail(term_text),
        MatchPriorityRule::PinyinInitials if command.title_search.has_pinyin() => {
            let initials = command.title_search.pinyin_initials();
            if initials == term_text {
                Some(100)
            } else if initials.starts_with(term_text) {
                Some(80)
            } else if contains_latin_term(initials, term_text) {
                Some(60)
            } else {
                None
            }
        }
        MatchPriorityRule::Prefix
            if command.title_lower.starts_with(term_text) && command.title_lower != term_text =>
        {
            Some(command.title_length_score)
        }
        MatchPriorityRule::WordInitials => {
            let initials = command.title_search.word_initials();
            if initials == term_text {
                Some(100)
            } else if initials.starts_with(term_text) {
                Some(80)
            } else if contains_latin_term(initials, term_text) {
                Some(60)
            } else {
                None
            }
        }
        MatchPriorityRule::Substring
            if text_matches_term(&command.title_lower, &command.title_search, term)
                && !command.title_lower.starts_with(term_text) =>
        {
            Some(command.title_length_score)
        }
        MatchPriorityRule::Keyword => {
            if command
                .keywords
                .iter()
                .any(|keyword| keyword_matches_term(&keyword.text, &keyword.search, term))
            {
                Some(80)
            } else {
                None
            }
        }
        MatchPriorityRule::Context => {
            if context_matches_term(&command.item.group, &command.group_lower, term) {
                Some(100)
            } else if context_matches_term(&command.item.subtitle, &command.subtitle_lower, term) {
                Some(60)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn text_matches_term(text_lower: &str, indexed: &SearchText, term: &QueryTerm<'_>) -> bool {
    if term.short_latin {
        indexed.matches_short_latin_word_fragment_lower(term.text)
    } else {
        text_lower.contains(term.text)
    }
}

fn keyword_matches_term(text_lower: &str, indexed: &SearchText, term: &QueryTerm<'_>) -> bool {
    if term.short_latin {
        indexed.matches_short_latin_term_lower(term.text)
    } else {
        text_lower.contains(term.text)
    }
}

fn context_matches_term(text: &str, text_lower: &str, term: &QueryTerm<'_>) -> bool {
    if term.short_latin {
        short_latin_whole_word_matches_lower(text, term.text)
    } else {
        text_lower.contains(term.text)
    }
}

fn about_result() -> SearchResult {
    SearchResult {
        item: LauncherItem {
            id: u64::MAX - 33,
            title: "关于 Pipit".to_owned(),
            subtitle: "版本、开源许可与 Slint 署名".to_owned(),
            description: "打开 About 窗口，可查看版本并访问 Slint 官网。".to_owned(),
            group: "Pipit".to_owned(),
            icon_text: "P".to_owned(),
            icon_kind: "about".to_owned(),
            accent: 0,
            shortcut: "打开".to_owned(),
            icon: None,
            is_header: false,
        },
        action: Action::ShowAbout,
        plugin_id: None,
        telemetry_id: Some("builtin.pipit".to_owned()),
        secondary_actions: Vec::new(),
    }
}

fn direct_target_result(query: &str) -> Option<SearchResult> {
    let trimmed = query.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }

    let bytes = trimmed.as_bytes();
    let is_http = bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://");
    let is_https = bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://");
    if (is_http || is_https) && !trimmed.chars().any(char::is_whitespace) {
        return Some(SearchResult {
            item: LauncherItem {
                id: u64::MAX - 30,
                title: "打开链接".to_owned(),
                subtitle: trimmed.to_owned(),
                description: "按回车 用默认浏览器打开这个链接。".to_owned(),
                group: "网页".to_owned(),
                icon_text: "web".to_owned(),
                icon_kind: "web".to_owned(),
                accent: 5,
                shortcut: "打开".to_owned(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenUri(trimmed.to_owned()),
            plugin_id: None,
            telemetry_id: Some("builtin.web".to_owned()),
            secondary_actions: Vec::new(),
        });
    }

    let path = std::path::Path::new(trimmed);
    if path.is_absolute() && path.exists() {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| trimmed.to_owned());
        return Some(SearchResult {
            item: LauncherItem {
                id: u64::MAX - 31,
                title: name,
                subtitle: trimmed.to_owned(),
                description: "按回车 打开这个路径。".to_owned(),
                group: "路径".to_owned(),
                icon_text: "路".to_owned(),
                icon_kind: if path.is_dir() { "folder" } else { "file" }.to_owned(),
                accent: 3,
                shortcut: "打开".to_owned(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenPath(path.to_path_buf()),
            plugin_id: None,
            telemetry_id: Some("builtin.files".to_owned()),
            secondary_actions: Vec::new(),
        });
    }

    None
}

fn is_low_value_home_app(name: &str, group: &str) -> bool {
    const ADMIN_GROUPS: &[&str] = &["administrative tools", "system tools", "windows tools"];
    const ADMIN_NAMES: &[&str] = &[
        "administrative tools",
        "component services",
        "computer management",
        "character map",
        "odbc data sources",
        "performance monitor",
        "resource monitor",
        "system information",
        "task scheduler",
        "windows memory diagnostic",
    ];
    let name = name.trim();
    let group = group.trim();
    let name_lower = (!name.is_ascii()).then(|| name.to_lowercase());
    let group_lower = (!group.is_ascii()).then(|| group.to_lowercase());
    let matches = |text: &str, lower: Option<&str>, candidate: &str| match lower {
        Some(lower) => lower == candidate,
        None => text.eq_ignore_ascii_case(candidate),
    };
    ADMIN_GROUPS
        .iter()
        .any(|value| matches(group, group_lower.as_deref(), value))
        || ADMIN_NAMES
            .iter()
            .any(|value| matches(name, name_lower.as_deref(), value))
}

fn rank_adjust(command: &Command) -> i64 {
    match &command.action {
        Action::OpenClipboardPage => 120,
        Action::OpenJsonTool
        | Action::OpenDiffTool
        | Action::OpenWindowsPage
        | Action::OpenPluginPage { .. }
        | Action::Notify { .. }
        | Action::PluginCommand { .. } => 100,
        Action::OpenSettings | Action::OpenMonitor | Action::ShowAbout => -140,
        Action::OpenPath(path) => {
            if path.extension().is_some_and(|extension| {
                matches!(
                    extension.to_string_lossy().to_ascii_lowercase().as_str(),
                    "exe" | "msi" | "lnk" | "url" | "appref-ms"
                )
            }) || path
                .parent()
                .and_then(|parent| parent.file_name())
                .is_some_and(|name| {
                    matches!(
                        name.to_string_lossy().to_ascii_lowercase().as_str(),
                        "start menu" | "programs" | "desktop"
                    )
                })
            {
                90
            } else if command.item.group == "应用" {
                160
            } else {
                0
            }
        }
        Action::Launch(_) => 140,
        Action::FocusWindow(_) => -700,
        Action::TerminateProcess { .. } => -900,
        _ => 0,
    }
}

fn quality_bonus(command: &Command) -> i64 {
    if command.item.group == "应用" {
        300
    } else if command.item.group == "系统" {
        450
    } else if matches!(
        command.action,
        Action::OpenPath(_) | Action::Launch(_) | Action::OpenUri(_)
    ) {
        120
    } else if matches!(
        command.action,
        Action::FocusWindow(_) | Action::TerminateProcess { .. }
    ) {
        0
    } else {
        260
    }
}

fn is_home_app(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_ascii() {
        return CURATED
            .iter()
            .any(|value| trimmed.eq_ignore_ascii_case(value));
    }
    let name = trimmed.to_lowercase();
    const CURATED: &[&str] = &[
        "visual studio code",
        "cursor",
        "zed",
        "sublime text",
        "notepad++",
        "intellij idea",
        "pycharm",
        "webstorm",
        "goland",
        "rustrover",
        "android studio",
        "google chrome",
        "microsoft edge",
        "firefox",
        "brave",
        "opera",
        "vivaldi",
        "wechat",
        "微信",
        "qq",
        "telegram",
        "discord",
        "slack",
        "zoom",
        "feishu",
        "飞书",
        "dingtalk",
        "钉钉",
        "spotify",
        "网易云音乐",
        "qq音乐",
        "potplayer",
        "vlc",
        "obs studio",
        "steam",
        "microsoft word",
        "microsoft excel",
        "microsoft powerpoint",
        "wps office",
        "wps",
        "notion",
        "obsidian",
        "typora",
        "onenote",
        "figma",
        "photoshop",
        "illustrator",
        "blender",
        "windows terminal",
        "terminal",
        "git bash",
        "docker desktop",
        "postman",
        "insomnia",
        "dbeaver",
        "navicat",
        "clash verge",
        "clash for windows",
        "v2rayn",
        "antigravity",
        "bitwarden",
        "1password",
        "everything",
        "powertoys",
        "notepad",
        "calculator",
        "task manager",
    ];
    CURATED.iter().any(|value| name == *value)
}

fn quicklink_result(link: &QuickLink, argument: &str, index: usize) -> SearchResult {
    SearchResult {
        item: LauncherItem {
            id: u64::MAX - 100 - index as u64,
            title: link.title.clone(),
            subtitle: format!("快捷链接 · {}", link.keyword),
            description: format!(
                "{}\n搜索参数：{}",
                link.url_template,
                if argument.is_empty() {
                    "（无）"
                } else {
                    argument
                }
            ),
            group: "快捷链接".to_owned(),
            icon_text: "链".to_owned(),
            icon_kind: "link".to_owned(),
            accent: 4,
            shortcut: "搜索".to_owned(),
            icon: None,
            is_header: false,
        },
        action: Action::OpenUri(quicklinks::expand_template(&link.url_template, argument)),
        plugin_id: None,
        telemetry_id: Some("builtin.web".to_owned()),
        secondary_actions: Vec::new(),
    }
}

fn clipboard_result(entry: &ClipboardEntry, index: usize, pinned: bool) -> SearchResult {
    let id = u64::MAX - 2_000 - index as u64;
    let pinned_label = if pinned { "已固定 · " } else { "" };
    let (title, subtitle, description, icon_text, icon) = match &entry.payload {
        ClipboardPayload::Text { text } => {
            let (chars, lines) = clipboard_text_stats(text);
            (
                clipboard_title(text),
                format!("剪贴板历史 · {pinned_label}{chars} 字符 · {lines} 行"),
                format!(
                    "本次会话最近复制的文本，共 {chars} 个字符。内容仅保存在 Pipit 内存中，退出后自动清空。"
                ),
                if pinned { "钉" } else { "剪" }.to_owned(),
                None,
            )
        }
        ClipboardPayload::Image(image) => {
            let size = format_bytes(image.bytes);
            (
                format!("图片 {}×{}", image.width, image.height),
                format!("剪贴板历史 · {pinned_label}图片 · {size}"),
                "仅本地暂存，退出清空".to_owned(),
                "图".to_owned(),
                image.thumbnail.clone(),
            )
        }
    };
    SearchResult {
        item: LauncherItem {
            id,
            title,
            subtitle,
            description,
            group: "剪贴板".to_owned(),
            icon_text,
            icon_kind: "clipboard".to_owned(),
            accent: 4,
            shortcut: "复制".to_owned(),
            icon,
            is_header: false,
        },
        action: Action::CopyClipboardEntry(entry.sequence),
        plugin_id: None,
        telemetry_id: Some("builtin.clipboard".to_owned()),
        secondary_actions: Vec::new(),
    }
}

/// Built-in web search engines addressed through colon prefixes (`g:`, `b:`…)
/// and the web scope.
pub struct WebEngineSpec {
    pub token: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub description: &'static str,
}

pub const WEB_ENGINE_SPECS: &[WebEngineSpec] = &[
    WebEngineSpec {
        token: "g",
        label: "Google",
        base_url: "https://www.google.com/search?q=",
        description: "Google 网页搜索",
    },
    WebEngineSpec {
        token: "b",
        label: "Bing",
        base_url: "https://www.bing.com/search?q=",
        description: "Bing 网页搜索",
    },
    WebEngineSpec {
        token: "bd",
        label: "百度",
        base_url: "https://www.baidu.com/s?wd=",
        description: "百度网页搜索",
    },
    WebEngineSpec {
        token: "gh",
        label: "GitHub",
        base_url: "https://github.com/search?q=",
        description: "GitHub 仓库搜索",
    },
    WebEngineSpec {
        token: "wiki",
        label: "维基百科",
        base_url: "https://zh.wikipedia.org/w/index.php?search=",
        description: "中文维基百科搜索",
    },
];

pub fn web_engine_for_key(key: &str) -> Option<&'static WebEngineSpec> {
    match key.trim().to_ascii_lowercase().as_str() {
        "g" | "google" => Some(&WEB_ENGINE_SPECS[0]),
        "b" | "bing" => Some(&WEB_ENGINE_SPECS[1]),
        "bd" | "baidu" => Some(&WEB_ENGINE_SPECS[2]),
        "gh" | "github" => Some(&WEB_ENGINE_SPECS[3]),
        "wiki" | "w" => Some(&WEB_ENGINE_SPECS[4]),
        _ => None,
    }
}

/// Parsed colon-prefixed web tool query such as `g:`, `g:rust`, `g：ip` or
/// `google:rust`. Both ASCII and full-width colons are accepted.
pub struct WebToolQuery {
    pub engine: &'static WebEngineSpec,
    pub prefix: String,
    pub argument: String,
}

pub fn parse_web_tool_query(raw: &str) -> Option<WebToolQuery> {
    let trimmed = raw.trim();
    let colon_pos = trimmed.find([':', '：'])?;
    let key = &trimmed[..colon_pos];
    if key.is_empty() || key.chars().any(char::is_whitespace) {
        return None;
    }
    let engine = web_engine_for_key(key)?;
    let colon_len = trimmed[colon_pos..]
        .chars()
        .next()
        .map_or(1, char::len_utf8);
    let argument = trimmed[colon_pos + colon_len..].trim().to_owned();
    Some(WebToolQuery {
        engine,
        prefix: format!("{}:", engine.token),
        argument,
    })
}

/// Guide row shown while typing a colon engine prefix with no argument yet.
pub fn web_tool_guide_result(web: &WebToolQuery) -> SearchResult {
    SearchResult {
        item: LauncherItem {
            id: u64::MAX - 300,
            title: format!("用 {} 搜索", web.engine.label),
            subtitle: format!(
                "回车锁定 {} 前缀，再输入关键词回车直接浏览器搜索",
                web.prefix
            ),
            description: format!(
                "锁定 {} 前缀后再输入关键词，回车直接用默认浏览器打开 {} 搜索；下方只显示浏览器历史记录。",
                web.prefix, web.engine.label
            ),
            group: "网页".to_owned(),
            icon_text: "搜".to_owned(),
            icon_kind: "web".to_owned(),
            accent: 5,
            shortcut: "Enter".to_owned(),
            icon: None,
            is_header: false,
        },
        action: Action::FillQuery(web.prefix.clone()),
        plugin_id: None,
        telemetry_id: Some("builtin.web".to_owned()),
        secondary_actions: Vec::new(),
    }
}

/// First-row web search action for a colon-prefixed query with an argument.
pub fn web_tool_search_result(web: &WebToolQuery) -> SearchResult {
    let encoded = percent_encode(&web.argument);
    SearchResult {
        item: LauncherItem {
            id: u64::MAX - 299,
            title: format!("用 {} 搜索：{}", web.engine.label, web.argument),
            subtitle: format!("{} · 使用默认浏览器", web.engine.description),
            description: format!(
                "在默认浏览器中打开 {} 搜索。查询只发送给你主动选择的搜索引擎。",
                web.engine.label
            ),
            group: "网页".to_owned(),
            icon_text: "搜".to_owned(),
            icon_kind: "web".to_owned(),
            accent: 5,
            shortcut: "Enter".to_owned(),
            icon: None,
            is_header: false,
        },
        action: Action::OpenUri(format!("{}{encoded}", web.engine.base_url)),
        plugin_id: None,
        telemetry_id: Some("builtin.web".to_owned()),
        secondary_actions: Vec::new(),
    }
}

fn prefixed_web_search(query: &str) -> Option<SearchResult> {
    let (prefix, remainder) = query.split_once(char::is_whitespace)?;
    let query = remainder.trim();
    if query.is_empty() {
        return None;
    }
    if let Some(engine) = web_engine_for_key(prefix) {
        return Some(web_tool_search_result(&WebToolQuery {
            engine,
            prefix: format!("{}:", engine.token),
            argument: query.to_owned(),
        }));
    }
    if prefix.eq_ignore_ascii_case("yt") {
        return Some(web_search_result_with_id(
            u64::MAX - 2,
            query,
            "YouTube",
            "https://www.youtube.com/results?search_query=",
            "YouTube 视频搜索",
        ));
    }
    None
}

pub(crate) fn enabled_web_search_results(
    query: &str,
    web: &crate::settings::WebSearchSettings,
) -> Vec<SearchResult> {
    let mut out = Vec::new();
    let engines = [
        (
            web.edge_bing,
            "Edge (Bing)",
            "https://www.bing.com/search?q=",
            "Bing 网页搜索",
        ),
        (
            web.google,
            "Google",
            "https://www.google.com/search?q=",
            "Google 网页搜索",
        ),
        (
            web.baidu,
            "百度",
            "https://www.baidu.com/s?wd=",
            "百度网页搜索",
        ),
        (
            web.github,
            "GitHub",
            "https://github.com/search?type=repositories&q=",
            "GitHub 仓库搜索",
        ),
        (
            web.wiki,
            "维基百科",
            "https://zh.wikipedia.org/w/index.php?search=",
            "中文维基百科搜索",
        ),
    ];
    for (idx, (enabled, engine, url, desc)) in engines.into_iter().enumerate() {
        if enabled {
            out.push(web_search_result_with_id(
                u64::MAX - 200 - idx as u64,
                query,
                engine,
                url,
                desc,
            ));
        }
    }
    out
}

/// 查询停在 FillQuery 前缀上但还没有参数时的提示行。
fn fill_query_hint_result(prefix: &str) -> SearchResult {
    let hint = prefix.trim_end();
    SearchResult {
        item: LauncherItem {
            id: u64::MAX - 60,
            title: format!("继续输入参数：{hint} …"),
            subtitle: "已填充工具前缀 · 输入内容后按回车 执行".to_owned(),
            description: "该工具需要参数才能执行。".to_owned(),
            group: "开发工具".to_owned(),
            icon_text: "换".to_owned(),
            icon_kind: "convert".to_owned(),
            accent: 5,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        },
        action: Action::FillQuery(prefix.to_owned()),
        plugin_id: None,
        telemetry_id: Some("builtin.transforms".to_owned()),
        secondary_actions: Vec::new(),
    }
}

fn web_search_result_with_id(
    id: u64,
    query: &str,
    engine: &str,
    base_url: &str,
    description: &str,
) -> SearchResult {
    let encoded = percent_encode(query);
    SearchResult {
        item: LauncherItem {
            id,
            title: format!("用 {engine} 搜索 “{query}”"),
            subtitle: format!("{description} · 使用默认浏览器"),
            description: format!(
                "在默认浏览器中打开 {engine} 搜索。查询只发送给你主动选择的搜索引擎。"
            ),
            group: "网页".to_owned(),
            icon_text: "搜".to_owned(),
            icon_kind: "web".to_owned(),
            accent: 5,
            shortcut: "搜索".to_owned(),
            icon: None,
            is_header: false,
        },
        action: Action::OpenUri(format!("{base_url}{encoded}")),
        plugin_id: None,
        telemetry_id: Some("builtin.web".to_owned()),
        secondary_actions: Vec::new(),
    }
}

fn plugin_action_to_action(
    plugin_id: &str,
    spec: &PluginActionSpec,
    argument: &str,
    settings: &std::collections::HashMap<String, String>,
) -> Action {
    match spec {
        PluginActionSpec::OpenUrl(template) => {
            Action::OpenUri(expand_plugin_template(template, argument, settings, true))
        }
        PluginActionSpec::CopyText(text) => {
            Action::CopyText(expand_plugin_template(text, argument, settings, false))
        }
        PluginActionSpec::FillQuery(prefix) => {
            Action::FillQuery(expand_plugin_template(prefix, argument, settings, false))
        }
        PluginActionSpec::OpenPage(page_id) => Action::OpenPluginPage {
            plugin_id: plugin_id.to_owned(),
            page_id: page_id.clone(),
        },
        PluginActionSpec::Notify(text) => Action::Notify {
            title: String::new(),
            body: expand_plugin_template(text, argument, settings, false),
        },
        PluginActionSpec::PluginCommand(command_id) => Action::PluginCommand {
            plugin_id: plugin_id.to_owned(),
            command_id: command_id.clone(),
            argument: argument.to_owned(),
        },
    }
}

fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

#[allow(clippy::too_many_arguments)]
fn add(
    commands: &mut Vec<Command>,
    keyword_table: &mut KeywordTable,
    id: u64,
    title: &'static str,
    subtitle: &'static str,
    description: &'static str,
    group: &'static str,
    icon_text: &'static str,
    accent: u8,
    action: Action,
    keywords: &[&'static str],
    priority: u8,
) {
    let icon_kind = semantic_icon_for_command(group, &action);
    commands.push(Command::new(
        LauncherItem {
            id,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            description: description.to_owned(),
            group: group.to_owned(),
            icon_text: icon_text.to_owned(),
            icon_kind: icon_kind.to_owned(),
            accent,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        },
        action,
        keywords,
        keyword_table,
        priority,
    ));
}

/// 把内置能力的 group 归类成稳定的遥测 ID。
///
/// 内置能力不是 `.pipitpkg` 包，没有 `plugin_id`；没有这个映射，
/// 性能面板里它们的调用数与耗时永远是 0。
fn telemetry_id_for_group(group: &str) -> Option<String> {
    let id = match group {
        "应用" => "builtin.apps",
        "文件" | "路径" => "builtin.files",
        "文件夹" => "builtin.folders",
        "计算" => "builtin.calculator",
        "换算" => "builtin.units",
        "转换" | "开发工具" => "builtin.transforms",
        "文件内容" => "builtin.content",
        "窗口" | "窗口管理" => "builtin.windows",
        "进程" => "builtin.processes",
        "剪贴板" => "builtin.clipboard",
        "网页" | "快捷链接" => "builtin.web",
        "系统" | "电源" => "builtin.system",
        "Pipit" | "设置" => "builtin.pipit",
        _ => return None,
    };
    Some(id.to_owned())
}

fn semantic_icon_for_command(group: &str, action: &Action) -> &'static str {
    match action {
        Action::OpenSettings => "settings",
        Action::OpenMonitor => "monitor",
        Action::ShowAbout => "about",
        Action::OpenClipboardPage => "clipboard",
        Action::OpenJsonTool => "json",
        Action::OpenDiffTool => "diff",
        Action::OpenWindowsPage => "window",
        Action::OpenPluginPage { .. } | Action::OpenPluginSettings { .. } => "plugin",
        Action::OpenDynamicDetail { .. } => "plugin",
        Action::DynamicEnterScope { .. } | Action::DynamicRetryQuery { .. } => "plugin",
        Action::Notify { .. } => "bell",
        Action::PluginCommand { .. } => "code",
        Action::RefreshFileIndex | Action::OpenSearchFoldersFile => "folder",
        Action::OpenDataFolder => "folder",
        Action::OpenQuickLinksFile => "link",
        Action::FillQuery(_) => "convert",
        Action::FillSearchQuery(_) | Action::DeleteSearchHistory(_) => "search",
        Action::EnableClipboard
        | Action::EnableClipboardPersistent
        | Action::DisableClipboard
        | Action::ClearClipboard
        | Action::ClearPinnedClipboard => "clipboard",
        Action::LockWorkstation
        | Action::SleepSystem
        | Action::RestartSystem
        | Action::PowerOffSystem
        | Action::LogOffUser
        | Action::ConfirmQuit => "power",
        Action::OpenRecycleBin | Action::EmptyRecycleBin => "folder",
        Action::Launch(program) => {
            if program.eq_ignore_ascii_case("calc.exe") {
                "calc"
            } else if program.eq_ignore_ascii_case("explorer.exe") {
                "folder"
            } else if program.eq_ignore_ascii_case("powershell.exe") {
                "command"
            } else if program.eq_ignore_ascii_case("taskmgr.exe") {
                "process"
            } else if program.eq_ignore_ascii_case("control.exe") {
                "settings"
            } else {
                "app"
            }
        }
        _ => match group {
            "文件夹" => "folder",
            "电源" => "power",
            "系统" => "settings",
            "系统设置" => "settings",
            "快捷链接" => "link",
            "网页" => "web",
            "应用" => "app",
            "开发工具" | "工具" => "convert",
            "插件" => "command",
            _ => "command",
        },
    }
}

fn command_allowed_in_home(command: &Command, settings: &AppSettings) -> bool {
    match command.item.group.as_str() {
        "应用" => settings.suggestions.builtin_tools,
        "系统" | "电源" => settings.suggestions.system_commands,
        "系统设置" => settings.suggestions.system_commands,
        "文件夹" => settings.suggestions.folders,
        "剪贴板" => settings.suggestions.clipboard,
        "窗口" | "窗口管理" => settings.suggestions.builtin_tools,
        "Pipit" | "快捷链接" => settings.suggestions.pipit_commands,
        "开发工具" => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        Action, AppEntry, Catalog, FileEntry, PluginActionSpec, ProcessEntry, QuickLink,
        WindowEntry, plugin_action_to_action,
    };
    use crate::frecency::Frecency;
    use crate::settings::{AppSettings, MatchPriorityRule};

    fn desktop_launch_title() -> Option<&'static str> {
        if cfg!(windows) {
            Some("打开记事本")
        } else {
            None
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_commands_open_bundles_instead_of_windows_executables() {
        let mut catalog = Catalog::new();
        catalog.use_macos_commands();
        assert!(
            !catalog
                .commands
                .iter()
                .any(|c| matches!(c.action, Action::Launch(_)))
        );
        for (query, app) in [
            ("访达", "Finder.app"),
            ("终端", "Terminal.app"),
            ("计算器", "Calculator.app"),
        ] {
            assert!(
                matches!(&catalog.search(query)[0].action, Action::OpenPath(path) if path.ends_with(app))
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_desktop_commands_respect_clipboard_opt_in() {
        let mut catalog = Catalog::new();
        catalog.use_macos_commands();
        assert!(
            catalog
                .search("窗口管理")
                .iter()
                .any(|r| r.action == Action::OpenWindowsPage)
        );
        assert!(
            catalog
                .search("clipboard persist")
                .iter()
                .any(|r| r.action == Action::EnableClipboardPersistent)
        );
        assert!(
            !catalog
                .search("clip")
                .iter()
                .any(|r| r.action == Action::OpenClipboardPage)
        );
        catalog.set_clipboard_enabled(true);
        assert!(
            catalog
                .search("clip")
                .iter()
                .any(|r| r.action == Action::OpenClipboardPage)
        );
    }

    #[test]
    fn empty_query_lists_real_commands_with_quit_last() {
        let catalog = Catalog::new();
        let results = catalog.search("");

        assert!(results.len() >= 10);
        if let Some(title) = desktop_launch_title() {
            assert_eq!(results[0].item.title, title);
        }
        assert!(matches!(
            results.last().unwrap().action,
            Action::ConfirmQuit
        ));
    }

    #[test]
    fn home_suggestions_prioritize_installed_apps() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: 42,
            name: "Zed".into(),
            path: PathBuf::from(r"C:\Zed.exe"),
            group: "Test".into(),
            icon: None,
        }]);

        let results = catalog.home_suggestions(&Frecency::default());

        assert_eq!(results.len(), 10);
        assert_eq!(results[0].item.title, "Zed");
    }

    #[test]
    fn title_prefix_wins_and_keywords_match_english_or_chinese() {
        let catalog = Catalog::new();

        if cfg!(windows) {
            assert_eq!(catalog.search("notepad")[0].item.title, "打开记事本");
            assert_eq!(catalog.search("记事本")[0].item.title, "打开记事本");
        }
        assert!(
            catalog
                .search("显示设置")
                .iter()
                .all(|result| result.item.group != "系统设置"),
            "platform settings pages moved to the first-party system-tools plugin"
        );
    }

    #[test]
    fn pinyin_initials_and_full_pinyin_match_chinese_titles() {
        let catalog = Catalog::new();

        if cfg!(windows) {
            let by_initials = catalog.search("jsb");
            assert!(
                by_initials
                    .iter()
                    .any(|result| result.item.title == "打开记事本")
            );
            let by_full = catalog.search("jishiben");
            assert!(
                by_full
                    .iter()
                    .any(|result| result.item.title == "打开记事本")
            );
            let by_shortcut = catalog.search("jsq");
            assert!(
                by_shortcut
                    .iter()
                    .any(|result| result.item.title == "打开计算器")
            );
        }
    }

    #[test]
    fn system_power_and_cleanup_commands_are_searchable() {
        let catalog = Catalog::new();

        assert!(matches!(
            catalog.search("清空回收站")[0].action,
            Action::EmptyRecycleBin
        ));
        assert!(matches!(
            catalog.search("sleep")[0].action,
            Action::SleepSystem
        ));
        assert!(matches!(
            catalog.search("重启")[0].action,
            Action::RestartSystem
        ));
        assert!(matches!(
            catalog.search("shutdown")[0].action,
            Action::PowerOffSystem
        ));
        assert!(matches!(
            catalog
                .search("注销")
                .into_iter()
                .find(|result| matches!(result.action, Action::LogOffUser))
                .map(|result| result.action)
                .expect("log off command should be present"),
            Action::LogOffUser
        ));
    }

    #[test]
    fn pinyin_initials_outrank_noisy_file_names() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: (1_u64 << 63) | 7,
            name: "微信".into(),
            path: PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\WeChat.lnk"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        catalog.set_files(vec![super::FileEntry {
            id: (1_u64 << 63) | 8,
            name: "wxid_demo".into(),
            path: PathBuf::from(r"C:\Users\Test\Documents\wxid_demo"),
            group: "Documents".into(),
            is_directory: true,
            icon: None,
        }]);

        let results = catalog.search("wx");

        assert_eq!(results[0].item.title, "微信");
    }

    #[test]
    fn short_latin_query_does_not_match_chinese_names_via_pinyin_noise() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![
            FileEntry {
                id: 2001,
                name: "视频".into(),
                path: PathBuf::from(r"C:\Users\Test\Videos\视频"),
                group: "Videos".into(),
                is_directory: true,
                icon: None,
            },
            FileEntry {
                id: 2002,
                name: "无标题视频 2023-11-18T122353".into(),
                path: PathBuf::from(r"C:\Users\Test\Videos\无标题视频 2023-11-18T122353"),
                group: "Videos".into(),
                is_directory: true,
                icon: None,
            },
            FileEntry {
                id: 2003,
                name: "图片视频备份".into(),
                path: PathBuf::from(r"C:\Users\Test\Videos\图片视频备份"),
                group: "Videos".into(),
                is_directory: true,
                icon: None,
            },
            FileEntry {
                id: 2004,
                name: "Pic".into(),
                path: PathBuf::from(r"C:\Users\Test\Pictures\Pic"),
                group: "Pictures".into(),
                is_directory: true,
                icon: None,
            },
            FileEntry {
                id: 2005,
                name: "Pipit验证文件".into(),
                path: PathBuf::from(r"C:\Users\Test\Downloads\Pipit验证文件.txt"),
                group: "Downloads".into(),
                is_directory: false,
                icon: None,
            },
        ]);

        let titles = catalog
            .search("pi")
            .into_iter()
            .map(|result| result.item.title)
            .collect::<Vec<_>>();

        assert!(
            titles.iter().any(|title| title == "Pic"),
            "英文名 Pic 仍应命中: {titles:?}"
        );
        assert!(
            titles.iter().any(|title| title == "Pipit验证文件"),
            "含英文前缀的名字仍应命中: {titles:?}"
        );
        assert!(
            !titles.iter().any(|title| title == "视频"),
            "pi 不应通过 shipin 命中「视频」: {titles:?}"
        );
        assert!(
            !titles.iter().any(|title| title == "图片视频备份"),
            "pi 不应通过 tupianshipin 命中「图片视频备份」: {titles:?}"
        );
        assert!(
            !titles.iter().any(|title| title.starts_with("无标题视频")),
            "pi 不应命中「无标题视频」: {titles:?}"
        );

        // 真正的拼音查询仍然可用。
        assert!(
            catalog
                .search("shipin")
                .iter()
                .any(|result| result.item.title == "视频")
        );
        assert!(
            catalog
                .search("sp")
                .iter()
                .any(|result| result.item.title == "视频")
        );
    }

    #[test]
    fn window_results_rank_below_launchable_matches() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: (1_u64 << 63) | 9,
            name: "Webex".into(),
            path: PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Webex.lnk"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        catalog.set_windows(vec![WindowEntry {
            hwnd: 5,
            title: "web".into(),
            process_name: "web.exe".into(),
        }]);

        let results = catalog.search("web");

        assert_eq!(results[0].item.title, "Webex");
    }

    #[test]
    fn all_terms_must_match() {
        let catalog = Catalog::new();
        assert!(
            catalog
                .search("系统 蓝牙")
                .iter()
                .all(|result| result.item.group != "系统设置"),
            "system settings pages are no longer host catalog entries"
        );
        let fallback = catalog.search("蓝牙 记事本");
        assert!(
            fallback.iter().all(|item| item.item.group != "网页"),
            "global queries must not append web links: {fallback:?}"
        );
    }

    #[test]
    fn calculator_is_not_evaluated_by_the_host_catalog() {
        let catalog = Catalog::new();
        let results = catalog.search("(12 + 8) * 3");

        assert!(
            results.iter().all(|result| {
                result.item.group != "计算" && result.action != Action::CopyText("60".into())
            }),
            "host inline calculator was retired; first-party developer-tools answers through the inline plugin lane: {results:?}"
        );
        assert!(results.iter().all(|result| result.item.group == "网页"));
    }

    #[test]
    fn web_prefixes_encode_unicode_and_return_one_action() {
        let catalog = Catalog::new();
        let results = catalog.search("g 你好 世界");

        assert_eq!(results.len(), 1);
        match &results[0].action {
            Action::OpenUri(url) => {
                assert_eq!(
                    url,
                    "https://www.google.com/search?q=%E4%BD%A0%E5%A5%BD%20%E4%B8%96%E7%95%8C"
                );
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn pasted_urls_and_absolute_paths_open_directly() {
        let catalog = Catalog::new();

        let url = catalog.search("https://example.com/docs?q=1");
        assert_eq!(url.len(), 1);
        assert_eq!(
            url[0].action,
            Action::OpenUri("https://example.com/docs?q=1".into())
        );

        let temp = std::env::temp_dir();
        let path = temp.display().to_string();
        let direct = catalog.search(&path);
        assert_eq!(direct.len(), 1);
        assert!(matches!(direct[0].action, Action::OpenPath(_)));
    }

    #[test]
    fn installed_apps_are_searchable_and_keep_their_open_action() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: (1_u64 << 63) | 42,
            name: "Visual Studio Code".into(),
            path: PathBuf::from(
                r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Visual Studio Code.lnk",
            ),
            group: "Development".into(),
            icon: None,
        }]);

        let results = catalog.search("visual studio");
        assert_eq!(results[0].item.title, "Visual Studio Code");
        assert!(matches!(results[0].action, Action::OpenPath(_)));
    }

    #[test]
    fn installed_apps_match_english_brand_aliases_and_shell_app_paths() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![
            AppEntry {
                id: (1_u64 << 63) | 43,
                name: "微信".into(),
                path: PathBuf::from(
                    r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\微信\微信.lnk",
                ),
                group: "微信".into(),
                icon: None,
            },
            AppEntry {
                id: (1_u64 << 63) | 44,
                name: "夸克".into(),
                path: PathBuf::from(
                    r"C:\Users\demo\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\夸克.lnk",
                ),
                group: "Start Menu".into(),
                icon: None,
            },
            AppEntry {
                id: (1_u64 << 63) | 45,
                name: "计算器".into(),
                path: PathBuf::from(
                    r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                ),
                group: "Start Menu".into(),
                icon: None,
            },
        ]);

        for query in ["微信", "wx", "weixin", "wechat"] {
            let results = catalog.search(query);
            assert!(
                results.iter().any(|result| result.item.title == "微信"),
                "query {query:?} should find 微信: {results:?}"
            );
        }
        assert!(
            catalog
                .search("quark")
                .iter()
                .any(|result| result.item.title == "夸克")
        );
        assert!(
            catalog
                .search("calculator")
                .iter()
                .any(|result| result.item.title == "计算器")
        );
        assert!(crate::commands::is_shell_app_path(std::path::Path::new(
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        )));
        assert!(!crate::commands::is_shell_app_path(std::path::Path::new(
            r"C:\Apps\demo.lnk"
        )));
    }

    #[test]
    fn clipboard_history_requires_opt_in_and_supports_clip_prefix() {
        let mut catalog = Catalog::new();
        assert!(
            catalog
                .search("clip")
                .iter()
                .all(|result| result.item.group != "剪贴板")
        );

        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "first copied value".into(),
        )]);
        let results = catalog.search("clip copied");

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].item.group, "剪贴板");
        assert_eq!(results[0].action, Action::CopyClipboardEntry(1));
    }

    #[test]
    fn disabled_clipboard_keywords_return_nothing_but_full_titles_still_work() {
        let mut catalog = Catalog::new();
        for keyword in [
            "clip",
            "clipboard",
            "jqb",
            "jtb",
            "剪贴板",
            "剪切板",
            "剪切",
        ] {
            let results = catalog.search(keyword);
            assert!(
                results.is_empty(),
                "disabled clipboard keyword `{keyword}` must yield no rows: {:?}",
                results
                    .iter()
                    .map(|r| r.item.title.as_str())
                    .collect::<Vec<_>>()
            );
        }
        // 完整标题与非关键词族查询仍可检索到既有启用命令。
        let by_title = catalog.search("开启剪贴板历史");
        assert!(by_title.iter().any(|r| r.action == Action::EnableClipboard));
        let persistent = catalog.search("开启剪贴板历史（持久保存）");
        assert!(
            persistent
                .iter()
                .any(|r| r.action == Action::EnableClipboardPersistent)
        );

        // 启用后同一关键词直接直出历史（不再有独立的剪贴板页面入口），且不再出现启用引导。
        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "first copied value".into(),
        )]);
        let enabled = catalog.search("剪贴板");
        assert_eq!(enabled[0].action, Action::CopyClipboardEntry(1));
        assert!(enabled[0].item.title.contains("first copied value"));
        assert!(enabled.iter().all(|r| r.action != Action::OpenClipboardPage
            && r.action != Action::EnableClipboard
            && r.action != Action::EnableClipboardPersistent));
    }

    #[test]
    fn exact_keyword_commands_beat_apps_with_a_similar_prefix() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: (1_u64 << 63) | 11,
            name: "Clipchamp".into(),
            path: PathBuf::from(r"C:\ProgramData\Start Menu\Programs\Clipchamp.lnk"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        // K7: with clipboard disabled the clipboard keyword yields no guidance
        // command at all.
        assert!(
            catalog
                .search("clip")
                .iter()
                .all(|r| r.item.group != "Pipit" && r.item.group != "剪贴板")
        );

        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "first copied value".into(),
        )]);
        let results = catalog.search("clip");

        assert_eq!(results[0].action, Action::CopyClipboardEntry(1));
        assert!(results[0].item.title.contains("first copied value"));
    }

    #[test]
    fn clipboard_pins_survive_new_capture_order_and_can_be_removed() {
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![
            crate::kernel::clipboard::text_entry(1, "first".into()),
            crate::kernel::clipboard::text_entry(2, "second".into()),
        ]);
        catalog.pin_clipboard(1);

        let results = catalog.search("clip");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].action, Action::CopyClipboardEntry(1));
        assert!(results[0].item.subtitle.contains("已固定"));
        assert_eq!(results[1].action, Action::CopyClipboardEntry(2));

        catalog.remove_clipboard_entry(1);
        let results = catalog.search("clip");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].action, Action::CopyClipboardEntry(2));
    }

    #[test]
    fn unit_conversion_is_not_evaluated_by_the_host_catalog() {
        let catalog = Catalog::new();
        let results = catalog.search("10 km to mi");
        assert!(
            results.iter().all(|result| {
                result.item.group != "换算" && !matches!(result.action, Action::CopyText(_))
            }),
            "host inline unit conversion was retired: {results:?}"
        );
        assert!(results.iter().all(|result| result.item.group == "网页"));
    }

    #[test]
    fn running_processes_are_searchable_by_name_without_prefix() {
        let mut catalog = Catalog::new();
        catalog.set_processes(vec![
            ProcessEntry {
                pid: 4242,
                name: "chrome.exe".into(),
            },
            ProcessEntry {
                pid: 5151,
                name: "notepad.exe".into(),
            },
        ]);

        let direct = catalog.search("chrome");
        assert!(
            direct
                .iter()
                .any(|result| result.item.group == "进程" && result.item.title == "chrome.exe"),
            "a plain query should surface running processes: {direct:?}"
        );
        assert_eq!(
            direct
                .iter()
                .find(|result| result.item.group == "进程")
                .map(|result| &result.action),
            Some(&Action::TerminateProcess {
                pid: 4242,
                name: "chrome.exe".into(),
            })
        );
        let by_pid = catalog.search("5151");
        assert!(
            by_pid.iter().any(|result| {
                result.item.group == "进程" && result.item.title == "notepad.exe"
            })
        );
        let pid_label = catalog.search("pi");
        assert!(
            pid_label.iter().all(|result| result.item.group != "进程"),
            "the display label `PID` must not make every process match `pi`: {pid_label:?}"
        );
    }

    #[test]
    fn process_prefix_ranking_prefers_exact_name_over_substring() {
        let mut catalog = Catalog::new();
        catalog.set_processes(vec![
            ProcessEntry {
                pid: 1,
                name: "chrome-helper.exe".into(),
            },
            ProcessEntry {
                pid: 2,
                name: "chrome.exe".into(),
            },
        ]);

        let ranked = catalog.search("kill chrome");
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].item.title, "chrome.exe");
        assert_eq!(ranked[1].item.title, "chrome-helper.exe");
    }

    #[test]
    fn disabled_process_plugin_hides_process_results() {
        let mut catalog = Catalog::new();
        catalog.set_processes(vec![ProcessEntry {
            pid: 4242,
            name: "chrome.exe".into(),
        }]);
        let mut settings = AppSettings::default();
        settings.plugins.processes = false;

        let results = catalog.search_with_settings("chrome", &Frecency::default(), &settings);
        assert!(
            results.iter().all(|result| result.item.group != "进程"),
            "processes must stay hidden when builtin.processes is disabled: {results:?}"
        );
    }

    #[test]
    fn system_settings_pages_are_owned_by_the_plugin_not_the_host_catalog() {
        let catalog = Catalog::new();
        assert!(
            catalog
                .search("蓝牙和设备")
                .iter()
                .all(|result| result.item.group != "系统设置"),
            "host catalog must not inject platform system settings pages"
        );
        let mut disabled = AppSettings::default();
        disabled.plugins.system_settings = false;
        assert!(
            catalog
                .search_with_settings("蓝牙和设备", &Frecency::default(), &disabled)
                .iter()
                .all(|result| result.item.group != "系统设置")
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn live_process_enumeration_feeds_search() {
        let processes = pipit_processes::list(64);
        assert!(
            !processes.is_empty(),
            "platform process enumeration must return local processes"
        );
        let entry = processes[0].clone();
        let mut catalog = Catalog::new();
        catalog.set_processes(
            processes
                .into_iter()
                .map(|process| ProcessEntry {
                    pid: process.pid,
                    name: process.name,
                })
                .collect(),
        );

        let results = catalog.search(&entry.name);
        assert!(
            results.iter().any(|result| {
                result.item.group == "进程"
                    && result.action
                        == Action::TerminateProcess {
                            pid: entry.pid,
                            name: entry.name.clone(),
                        }
            }),
            "live process {} ({}) should be searchable: {results:?}",
            entry.name,
            entry.pid
        );
    }

    #[test]
    fn home_suggestions_are_not_flooded_by_system_settings_pages() {
        let catalog = Catalog::new();
        let home = catalog.home_suggestions(&Frecency::default());
        assert_eq!(home.len(), 10);
        if let Some(title) = desktop_launch_title() {
            assert_eq!(home[0].item.title, title);
        }
        let settings_rows = home
            .iter()
            .filter(|result| result.item.group == "系统设置")
            .count();
        assert!(
            settings_rows <= 5,
            "home suggestions must stay at the five legacy settings entries: {home:?}"
        );
    }

    #[test]
    fn window_and_process_prefixes_are_explicit_and_bounded() {
        use crate::commands::WindowLayout;
        let mut catalog = Catalog::new();
        catalog.set_windows(vec![
            WindowEntry {
                hwnd: 11,
                title: "Editor - main.rs".into(),
                process_name: "code.exe".into(),
            },
            WindowEntry {
                hwnd: 22,
                title: "Browser - docs".into(),
                process_name: "chrome.exe".into(),
            },
        ]);
        catalog.set_processes(vec![ProcessEntry {
            pid: 4242,
            name: "chrome.exe".into(),
        }]);

        let windows = catalog.search("win editor");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].action, Action::FocusWindow(11));

        let layout = catalog.search("maximize");
        assert!(
            layout
                .iter()
                .any(|result| result.action == Action::OpenWindowsPage)
        );

        // Global quick commands pin/unpin the window that was foreground before
        // Pipit opened; hwnd 0 resolves to last_foreground_window at execution.
        let pin = catalog.search("置顶");
        assert!(
            pin.iter()
                .any(|result| result.action == Action::Layout(0, WindowLayout::Topmost)),
            "窗口置顶 command must be searchable globally: {pin:?}"
        );
        assert!(
            pin.iter()
                .any(|result| result.action == Action::Layout(0, WindowLayout::UnpinTopmost)),
            "取消置顶 command must be searchable globally: {pin:?}"
        );
        let exact = catalog.search("窗口置顶");
        assert_eq!(
            exact[0].action,
            Action::Layout(0, WindowLayout::Topmost),
            "exact 窗口置顶 query should lead with the pin command"
        );
        assert!(
            !layout
                .iter()
                .any(|result| matches!(result.action, Action::Layout(..)))
        );

        let processes = catalog.search("kill chrome");
        assert_eq!(processes.len(), 1);
        assert_eq!(
            processes[0].action,
            Action::TerminateProcess {
                pid: 4242,
                name: "chrome.exe".into(),
            }
        );
    }

    #[test]
    fn personal_quicklinks_take_priority_over_builtin_web_prefixes() {
        let mut catalog = Catalog::new();
        catalog.set_quicklinks_for_test(vec![QuickLink {
            keyword: "g".into(),
            title: "Custom Google".into(),
            url_template: "https://example.com/?q={query}".into(),
        }]);

        let results = catalog.search("g rust");
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].action,
            Action::OpenUri("https://example.com/?q=rust".into())
        );
    }

    #[test]
    fn quicklink_commands_describe_add_edit_and_remove_actions() {
        let mut catalog = Catalog::new();
        catalog.set_quicklinks_for_test(vec![QuickLink {
            keyword: "gh".into(),
            title: "GitHub".into(),
            url_template: "https://github.com/search?q={query}".into(),
        }]);

        assert_eq!(
            catalog.search("link add docs https://docs.example.com/?q={query}")[0].action,
            Action::QuickLinkAdd {
                keyword: "docs".into(),
                title: "docs".into(),
                url_template: "https://docs.example.com/?q={query}".into(),
            }
        );
        assert_eq!(
            catalog.search("link remove gh")[0].action,
            Action::QuickLinkRemove("gh".into())
        );
        assert_eq!(catalog.search("link")[0].item.group, "快捷链接");
    }

    #[test]
    fn settings_gate_home_suggestions_categories_and_limit() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![FileEntry {
            id: 900_001,
            name: "ProjectReadme".into(),
            path: "C:\\docs\\ProjectReadme.md".into(),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);

        let mut settings = AppSettings::default();
        settings.suggestions.installed_apps = false;
        settings.suggestions.builtin_tools = false;
        settings.suggestions.system_commands = false;
        settings.suggestions.folders = false;
        settings.suggestions.pipit_commands = false;
        settings.suggestions.recent_files = true;
        settings.suggestions.limit = 5;

        // Files are tab-only by default, so recent files stay out of home.
        let results = catalog.home_suggestions_with_settings(&Frecency::default(), &settings);
        assert!(results.is_empty());

        settings.set_default_search_source(crate::settings::DEFAULT_SEARCH_SOURCE_FILES, true);
        let results = catalog.home_suggestions_with_settings(&Frecency::default(), &settings);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].item.title, "ProjectReadme");

        let mut limited = AppSettings::default();
        limited.suggestions.limit = 4;
        assert_eq!(
            catalog
                .home_suggestions_with_settings(&Frecency::default(), &limited)
                .len(),
            4
        );
    }

    #[test]
    fn disabling_plugins_hides_their_results_while_keeping_settings_accessible() {
        let catalog = Catalog::new();
        let mut settings = AppSettings::default();
        settings.plugins.calculator = false;
        settings.plugins.units = false;
        settings.plugins.transforms = false;
        settings.plugins.web_search = false;
        settings.plugins.apps = false;
        settings.plugins.system = false;

        assert!(
            catalog
                .search_with_settings("1+2", &Frecency::default(), &settings)
                .is_empty()
        );
        assert!(
            catalog
                .search_with_settings("10 km to mi", &Frecency::default(), &settings)
                .is_empty()
        );
        let settings_hit = catalog.search_with_settings("设置", &Frecency::default(), &settings);
        assert!(
            settings_hit
                .iter()
                .any(|result| result.action == Action::OpenSettings)
        );
    }

    #[test]
    fn chinese_shorthands_find_clipboard_and_dev_tools() {
        let mut catalog = Catalog::new();
        // K7: clipboard disabled -> the clipboard keyword surfaces nothing,
        // not even an "enable clipboard history" guidance command.
        assert!(
            catalog
                .search("jqb")
                .iter()
                .all(|r| !r.item.title.contains("剪贴板"))
        );

        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "hello pipit".into(),
        )]);
        let jqb = catalog.search("jqb");
        assert_eq!(jqb.len(), 1);
        assert_eq!(jqb[0].action, Action::CopyClipboardEntry(1));
        assert_eq!(jqb[0].item.group, "剪贴板");

        let b64 = catalog.search("base64");
        assert!(
            b64.iter()
                .any(|r| r.item.group == "开发工具" && matches!(r.action, Action::FillQuery(_)))
        );
        let kfgj = catalog.search("kfgj");
        assert!(kfgj.iter().any(|r| r.item.group == "开发工具"));
    }

    #[test]
    fn web_search_rows_are_not_appended_to_global_queries() {
        let catalog = Catalog::new();
        let results = catalog.search("notepad");
        if cfg!(windows) {
            assert_eq!(results[0].item.title, "打开记事本");
        }
        assert!(
            results.iter().all(|r| r.item.group != "网页"),
            "ordinary global queries must not append web links: {results:?}"
        );
    }

    #[test]
    fn colon_web_prefixes_show_guide_or_single_search_action() {
        let catalog = Catalog::new();
        let guides = [
            ("g:", "g:", "用 Google 搜索"),
            ("g：", "g:", "用 Google 搜索"),
            ("google:", "g:", "用 Google 搜索"),
            ("b:", "b:", "用 Bing 搜索"),
            ("bd:", "bd:", "用 百度 搜索"),
            ("gh:", "gh:", "用 GitHub 搜索"),
            ("wiki:", "wiki:", "用 维基百科 搜索"),
        ];
        for (query, expected_prefix, expected_title) in guides {
            let guide = catalog.search(query);
            assert_eq!(guide.len(), 1, "query {query:?}");
            assert_eq!(
                guide[0].action,
                Action::FillQuery(expected_prefix.to_owned()),
                "query {query:?}"
            );
            assert_eq!(guide[0].item.title, expected_title, "query {query:?}");
            assert!(guide[0].item.subtitle.contains("回车锁定"));
        }
        let google = catalog.search("g:rust");
        assert_eq!(google.len(), 1);
        assert_eq!(google[0].item.title, "用 Google 搜索：rust");
        assert_eq!(
            google[0].action,
            Action::OpenUri("https://www.google.com/search?q=rust".into())
        );
        let full_width = catalog.search("g：ip");
        assert_eq!(full_width[0].item.title, "用 Google 搜索：ip");
        let alias = catalog.search("google:rust");
        assert_eq!(alias[0].item.title, "用 Google 搜索：rust");
    }

    #[test]
    fn home_suggestions_put_actually_used_items_first() {
        let catalog = Catalog::new();
        let mut frecency = Frecency::default();
        // Record usage of a low-priority command (id=20: 打开回收站).
        frecency.record(20);
        let home = catalog.home_suggestions(&frecency);
        assert_eq!(home[0].item.id, 20);
    }

    #[test]
    fn installed_pipitpkg_plugins_inject_commands_and_prefix() {
        use crate::plugin_packages::{InstalledPlugin, parse_package};
        let pkg = parse_package(
            "PIPIT-PLUGIN-V1\n[plugin]\nid = com.test.docs\nname = Docs\nversion = 1.0.0\n[command.rs]\ntitle = Rust Docs\nkeywords = rust, wd\nprefix = rs\naction = open_url\nvalue = https://doc.rust-lang.org/std/?search={query}\n",
        )
        .unwrap();
        let mut catalog = Catalog::new();
        catalog.set_installed_plugins(vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }]);

        let by_kw = catalog.search("rust");
        assert!(
            by_kw
                .iter()
                .any(|r| r.item.group == "工具" && r.plugin_id.is_some())
        );

        let by_prefix = catalog.search("rs vec");
        assert_eq!(by_prefix.len(), 1);
        assert_eq!(
            by_prefix[0].action,
            Action::OpenUri("https://doc.rust-lang.org/std/?search=vec".into())
        );
        assert_eq!(by_prefix[0].plugin_id.as_deref(), Some("com.test.docs"));
    }

    #[test]
    fn source_policy_filters_deep_catalog_sources_per_scope() {
        use crate::commands::CatalogSourcePolicy;
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: (1_u64 << 63) | 1,
            name: "deep sample app".into(),
            path: PathBuf::from(r"C:\Apps\Sample.lnk"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        catalog.set_files(vec![FileEntry {
            id: 501,
            name: "deep sample file".into(),
            path: PathBuf::from(r"C:\docs\deep sample file.txt"),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);
        catalog.set_windows(vec![WindowEntry {
            hwnd: 77,
            title: "deep sample window".into(),
            process_name: "sample.exe".into(),
        }]);
        catalog.set_processes(vec![ProcessEntry {
            pid: 5151,
            name: "deep sample process".into(),
        }]);
        let settings = AppSettings::default();
        let default_policy = CatalogSourcePolicy {
            apps: true,
            files: false,
            windows: false,
            processes: false,
        };
        let results = catalog.search_with_source_policy(
            "deep sample",
            &Frecency::default(),
            &settings,
            default_policy,
        );
        let titles: Vec<&str> = results.iter().map(|r| r.item.title.as_str()).collect();
        assert!(titles.iter().any(|t| t.contains("app")), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains("file")), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains("window")), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains("process")), "{titles:?}");

        let files_results = catalog.search_with_source_policy(
            "deep sample",
            &Frecency::default(),
            &settings,
            CatalogSourcePolicy {
                apps: false,
                files: true,
                windows: false,
                processes: false,
            },
        );
        assert!(files_results.iter().any(|r| r.item.title.contains("file")));
        assert!(files_results.iter().all(|r| !r.item.title.contains("app")));

        let process_results = catalog.search_with_source_policy(
            "deep sample process",
            &Frecency::default(),
            &settings,
            CatalogSourcePolicy {
                apps: false,
                files: false,
                windows: false,
                processes: true,
            },
        );
        assert!(
            process_results
                .iter()
                .any(|r| matches!(r.action, Action::TerminateProcess { pid: 5151, .. }))
        );
    }

    #[test]
    fn files_and_folders_have_distinct_groups_and_monitor_is_searchable() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![
            FileEntry {
                id: 1001,
                name: "readme.md".into(),
                path: PathBuf::from(r"C:\docs\readme.md"),
                group: "Docs".into(),
                is_directory: false,
                icon: None,
            },
            FileEntry {
                id: 1002,
                name: "docs".into(),
                path: PathBuf::from(r"C:\docs"),
                group: "Home".into(),
                is_directory: true,
                icon: None,
            },
        ]);
        let hits = catalog.search("readme");
        assert!(
            hits.iter()
                .any(|r| r.item.id == 1001 && r.item.group == "文件")
        );
        let folder_hits = catalog.search("docs");
        assert!(
            folder_hits
                .iter()
                .any(|r| r.item.id == 1002 && r.item.group == "文件夹")
        );
        let counts = catalog.inventory_counts();
        assert_eq!(counts.1, 1);
        assert_eq!(counts.2, 1);

        assert!(
            catalog
                .search("xnjk")
                .iter()
                .any(|r| r.action == Action::OpenMonitor)
        );
    }

    #[test]
    fn fill_query_tools_hide_themselves_once_the_prefix_is_filled() {
        let catalog = Catalog::new();

        // 还没填前缀：工具项本身可见，回车可以填入前缀。
        let discoverable = catalog.search("base64");
        assert!(
            discoverable
                .iter()
                .any(|r| matches!(r.action, Action::FillQuery(_))),
            "工具项在未填前缀时应当可见: {:?}",
            discoverable
                .iter()
                .map(|r| &r.item.title)
                .collect::<Vec<_>>()
        );

        // 回车后查询变成 "base64 "（带尾空格）：工具项必须隐藏，否则会死循环。
        // 注意 `search` 内部会 trim，所以这里用带尾空格的形式传入才能覆盖真实路径。
        // 只用工具表里真实存在的 action_prefix。
        for query in ["base64 ", "b64d ", "urlencode ", "hex "] {
            let after_fill = catalog.search(query);
            assert!(
                !after_fill
                    .iter()
                    .any(|r| matches!(r.action, Action::FillQuery(_))
                        && r.item.id != u64::MAX - 60),
                "前缀 {query:?} 已填充，所有 FillQuery 工具项都不应再出现: {:?}",
                after_fill.iter().map(|r| &r.item.title).collect::<Vec<_>>()
            );
        }

        // 带上参数后不再出现工具项；编解码结果由 developer-tools 插件异步提供。
        let with_arg = catalog.search("base64 hello");
        assert!(
            !with_arg
                .iter()
                .any(|r| matches!(r.action, Action::FillQuery(_)))
        );
        assert!(
            !with_arg
                .iter()
                .any(|r| matches!(r.action, Action::CopyText(_))),
            "host must not evaluate encode inline anymore: {with_arg:?}"
        );
        assert!(with_arg.iter().all(|r| r.item.group == "网页"));
    }

    #[test]
    fn awaiting_prefix_shows_a_hint_instead_of_an_empty_list() {
        let catalog = Catalog::new();
        let results = catalog.search("b64d ");
        assert!(!results.is_empty(), "停在前缀上时不应是空白列表");
        assert!(
            results[0].item.title.starts_with("继续输入参数"),
            "应当给出继续输入的提示: {:?}",
            results.iter().map(|r| &r.item.title).collect::<Vec<_>>()
        );
    }

    #[test]
    fn plugin_fill_query_expands_query_and_settings_templates() {
        let mut settings = std::collections::HashMap::new();
        settings.insert("org".to_owned(), "pipit".to_owned());
        let action = plugin_action_to_action(
            "com.test.org",
            &PluginActionSpec::FillQuery("{setting.org} search {query}".into()),
            "abc",
            &settings,
        );
        assert_eq!(action, Action::FillQuery("pipit search abc".into()));

        let empty_arg = plugin_action_to_action(
            "com.test.org",
            &PluginActionSpec::FillQuery("{setting.org} {query}".into()),
            "",
            &settings,
        );
        assert_eq!(empty_arg, Action::FillQuery("pipit ".into()));
    }

    #[test]
    fn plugin_fill_query_with_trailing_space_uses_the_tool_token_flow() {
        use crate::plugin_packages::{InstalledPlugin, parse_package};
        let pkg = parse_package(
            "PIPIT-PLUGIN-V1\n[plugin]\nid = com.test.search\nname = Search\nversion = 1.0.0\n[command.open-search]\ntitle = OpenCode 搜索\nkeywords = opencode\naction = fill_query\nvalue = opencode search {query}\n",
        )
        .unwrap();
        let mut catalog = Catalog::new();
        catalog.set_installed_plugins(vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }]);

        let discovered = catalog.search("opencode");
        let command = discovered
            .iter()
            .find(|result| result.plugin_id.as_deref() == Some("com.test.search"))
            .expect("plugin fill_query command should be discoverable");
        assert_eq!(command.action, Action::FillQuery("opencode search ".into()));

        let awaiting = catalog.search("opencode search ");
        assert_eq!(
            awaiting[0].action,
            Action::FillQuery("opencode search ".into())
        );
        assert!(awaiting[0].item.title.starts_with("继续输入参数"));
    }

    #[test]
    fn plugin_fill_query_and_prefix_use_declared_setting_defaults() {
        use crate::plugin_packages::{InstalledPlugin, parse_package};

        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V1
[plugin]
id = com.test.setting-default-flow
name = Settings Flow
version = 1.0.0
[setting.prefix]
label = 前缀
default = base64
[setting.tag]
label = 标签
default = pipit
[command.search]
title = 转 Base64
keywords = b64demo
action = fill_query
value = {setting.prefix} {query}
[command.open]
title = 示例搜索
keywords = exdemo
prefix = ex
action = open_url
value = https://example.com/?q={setting.tag}-{query}
",
        )
        .unwrap();
        let mut catalog = Catalog::new();
        catalog.set_installed_plugins(vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }]);

        let discovered = catalog.search("b64demo");
        let command = discovered
            .iter()
            .find(|result| result.plugin_id.as_deref() == Some("com.test.setting-default-flow"))
            .expect("plugin fill_query command should be discoverable");
        assert_eq!(command.action, Action::FillQuery("base64 ".into()));

        let prefixed = catalog.search("ex hello world");
        assert_eq!(
            prefixed[0].action,
            Action::OpenUri("https://example.com/?q=pipit-hello%20world".into())
        );
    }

    #[test]
    fn clipboard_keywords_list_history_directly_without_a_page_entry() {
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "hello pipit".into(),
        )]);

        for query in ["剪切", "剪切板", "剪贴板", "clip"] {
            let results = catalog.search(query);
            assert_eq!(
                results[0].action,
                Action::CopyClipboardEntry(1),
                "query {query:?} must list history directly below the search box"
            );
            assert!(
                results
                    .iter()
                    .all(|r| r.action != Action::OpenClipboardPage)
            );
        }
        assert_eq!(
            catalog.search("clip hello")[0].action,
            Action::CopyClipboardEntry(1)
        );

        catalog.set_clipboard_entries(Vec::new());
        assert!(
            catalog
                .search("剪切")
                .iter()
                .all(|result| !matches!(result.action, Action::CopyClipboardEntry(_)))
        );
    }

    #[test]
    fn clipboard_keyword_lists_history_directly_newest_first_and_pinned_first() {
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        let entries = (1..=25)
            .map(|sequence| {
                crate::kernel::clipboard::text_entry(sequence, format!("item {sequence}"))
            })
            .collect();
        catalog.set_clipboard_entries(entries);

        let results = catalog.search("clip");
        assert_eq!(results.len(), 20, "20 newest history rows directly");
        assert_eq!(results[0].action, Action::CopyClipboardEntry(25));
        assert_eq!(results[19].action, Action::CopyClipboardEntry(6));

        catalog.pin_clipboard(3);
        let results = catalog.search("clip");
        assert_eq!(results[0].action, Action::CopyClipboardEntry(3));
        assert!(results[0].item.subtitle.contains("已固定"));
        assert_eq!(results[1].action, Action::CopyClipboardEntry(25));
    }

    #[test]
    fn clipboard_keyword_still_lists_history_when_page_switch_is_off() {
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        catalog.set_clipboard_entries(vec![crate::kernel::clipboard::text_entry(
            1,
            "hello pipit".into(),
        )]);
        catalog.set_clipboard_page_enabled(false);

        let results = catalog.search("剪贴板");
        assert!(
            results
                .iter()
                .all(|result| result.action != Action::OpenClipboardPage)
        );
        assert_eq!(results[0].action, Action::CopyClipboardEntry(1));
    }

    #[test]
    fn clipboard_keyword_shows_images_and_filter_prefix_matches_text_only() {
        let mut catalog = Catalog::new();
        catalog.set_clipboard_enabled(true);
        let image = pipit_protocol::view::ClipboardImageInfo {
            file: PathBuf::from("clipboard-images/2.png"),
            width: 800,
            height: 600,
            bytes: 2048,
            fingerprint: 7,
            thumbnail: None,
        };
        catalog.set_clipboard_entries(vec![
            crate::kernel::clipboard::text_entry(1, "explain 图片 here".into()),
            crate::kernel::clipboard::image_entry(2, image),
        ]);

        let results = catalog.search("clip");
        assert_eq!(results[0].action, Action::CopyClipboardEntry(2));
        assert_eq!(results[0].item.title, "图片 800×600");
        assert_eq!(results[0].item.description, "仅本地暂存，退出清空");
        assert!(results[0].item.subtitle.contains("图片"));
        assert!(results[0].item.subtitle.contains("2.0 KB"));
        assert_eq!(results[1].action, Action::CopyClipboardEntry(1));

        // `clip <filter>` keeps its text-only behavior.
        let filtered = catalog.search("clip 图片");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].action, Action::CopyClipboardEntry(1));
    }

    #[test]
    fn remove_app_path_drops_matching_apps_and_files() {
        let shortcut = PathBuf::from(r"C:\Users\Yang\Desktop\Ghost App.lnk");
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: 77,
            name: "Ghost App".into(),
            path: shortcut.clone(),
            group: "Desktop".into(),
            icon: None,
        }]);
        catalog.set_files(vec![FileEntry {
            id: 900_077,
            name: "Ghost App.lnk".into(),
            path: shortcut.clone(),
            group: "Desktop".into(),
            is_directory: false,
            icon: None,
        }]);

        assert!(catalog.search("ghost").iter().any(|result| matches!(
            &result.action,
            Action::OpenPath(path) if path == &shortcut
        )));
        assert!(catalog.remove_app_path(&shortcut));
        assert!(!catalog.search("ghost").iter().any(|result| matches!(
            &result.action,
            Action::OpenPath(path) if path == &shortcut
        )));
        assert!(!catalog.remove_app_path(&shortcut));
    }

    #[test]
    fn plugin_commands_forward_declared_icon_kind() {
        use crate::plugin_packages::{InstalledPlugin, parse_package};

        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V2
[plugin]
id = com.test.icon
name = Icon Plugin
version = 1.0.0
kind = command
icon = code
[command.run]
title = Icon Tool
keywords = icontool
action = copy_text
value = ok
",
        )
        .unwrap();
        let mut catalog = Catalog::new();
        catalog.set_installed_plugins(vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }]);
        let result = catalog
            .search("icontool")
            .into_iter()
            .find(|result| result.plugin_id.as_deref() == Some("com.test.icon"))
            .expect("plugin command should be searchable");
        assert_eq!(result.item.icon_kind, "code");

        let browsed = catalog.browse_with_settings(&AppSettings::default());
        let browsed_plugin = browsed
            .iter()
            .find(|result| result.plugin_id.as_deref() == Some("com.test.icon"))
            .expect("plugin command should be listed when browsing");
        assert_eq!(browsed_plugin.item.icon_kind, "code");
    }

    #[test]
    fn browse_lists_complete_scope_contents_without_home_cap() {
        let mut catalog = Catalog::new();
        catalog.set_files(
            (0..12)
                .map(|index| FileEntry {
                    id: 910_000 + index,
                    name: format!("browse-file-{index:02}.txt"),
                    path: PathBuf::from(format!(r"C:\docs\browse-file-{index:02}.txt")),
                    group: "Docs".into(),
                    is_directory: false,
                    icon: None,
                })
                .collect(),
        );
        let browsed = catalog.browse_with_settings(&AppSettings::default());

        let files = browsed
            .iter()
            .filter(|result| result.item.group == "文件")
            .count();
        assert_eq!(files, 12);
        assert!(
            browsed
                .iter()
                .any(|result| result.action == Action::OpenSettings)
        );
        assert!(
            !browsed
                .iter()
                .any(|result| result.action == Action::OpenClipboardPage)
        );
    }

    #[test]
    fn clear_helpers_release_volatile_file_and_app_caches() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: 1,
            name: "Demo".into(),
            path: PathBuf::from(r"C:\Demo.lnk"),
            group: "Apps".into(),
            icon: None,
        }]);
        catalog.set_files(vec![FileEntry {
            id: 2,
            name: "demo.txt".into(),
            path: PathBuf::from(r"C:\demo.txt"),
            group: "Docs".into(),
            is_directory: false,
            icon: None,
        }]);
        catalog.set_windows(vec![WindowEntry {
            hwnd: 42,
            title: "Editor".into(),
            process_name: "code.exe".into(),
        }]);
        catalog.set_processes(vec![ProcessEntry {
            pid: 99,
            name: "code.exe".into(),
        }]);
        assert!(catalog.has_windows());
        assert!(catalog.has_processes());

        catalog.clear_volatile();
        assert!(!catalog.has_windows());
        assert!(!catalog.has_processes());

        catalog.clear_files();
        catalog.clear_apps();
        let (apps, files, folders, _, _, _) = catalog.inventory_counts();
        assert_eq!((apps, files, folders), (0, 0, 0));
    }

    #[test]
    fn plugin_secondary_actions_and_open_page_use_cached_settings() {
        use crate::plugin_packages::{InstalledPlugin, parse_package};
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.wb
name = WB
version = 1.0.0
[setting.env]
label = Env
type = select
options = dev, prod
default = dev
[command.open]
title = Workbench
keywords = wb
prefix = wb
action = open_page
value = main
[command.open.action.copy-env]
label = Copy Env
action = copy_text
value = env={setting.env}:{query}
[page.main]
kind = list
title = Main Page
",
        )
        .unwrap();
        let mut cache = std::collections::HashMap::new();
        let mut plugin_cfg = std::collections::HashMap::new();
        plugin_cfg.insert("env".to_owned(), "prod".to_owned());
        cache.insert("com.test.wb".to_owned(), plugin_cfg);

        let mut catalog = Catalog::new();
        catalog.set_installed_plugins_with_cache(
            vec![InstalledPlugin {
                package: pkg,
                enabled: true,
                bundled: false,
                bundled_policy: None,
            }],
            &cache,
        );

        let found = catalog.search("Workbench");
        let cmd = found
            .iter()
            .find(|r| r.plugin_id.as_deref() == Some("com.test.wb"))
            .expect("plugin command found");
        assert_eq!(
            cmd.action,
            Action::OpenPluginPage {
                plugin_id: "com.test.wb".into(),
                page_id: "main".into(),
            }
        );
        assert_eq!(cmd.secondary_actions.len(), 1);
        assert_eq!(cmd.secondary_actions[0].0, "Copy Env");
        assert_eq!(
            cmd.secondary_actions[0].1,
            Action::CopyText("env=prod:".into())
        );

        let prefixed = catalog.search("wb api");
        assert_eq!(prefixed.len(), 1);
        assert_eq!(
            prefixed[0].secondary_actions[0].1,
            Action::CopyText("env=prod:api".into())
        );
    }

    #[test]
    fn file_extensions_are_separate_keywords_not_merged_with_the_stem() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![FileEntry {
            id: 9203,
            name: "package".into(),
            path: PathBuf::from(r"C:\Projects\demo\package.json"),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);

        assert!(
            catalog
                .search("json")
                .iter()
                .any(|result| result.item.title == "package")
        );
        assert!(
            catalog
                .search("js")
                .iter()
                .any(|result| result.item.title == "package")
        );
        assert!(
            catalog
                .search("pi")
                .iter()
                .all(|result| result.item.title != "package")
        );
        assert!(
            catalog
                .search("pj")
                .iter()
                .all(|result| result.item.title != "package")
        );
    }

    #[test]
    fn displayed_file_extensions_do_not_create_cross_suffix_initials() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![FileEntry {
            id: 9204,
            name: "package.json".into(),
            path: PathBuf::from(r"C:\Projects\demo\package.json"),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);

        assert!(
            catalog
                .search("json")
                .iter()
                .any(|result| result.item.title == "package.json")
        );
        assert!(
            catalog
                .search("js")
                .iter()
                .any(|result| result.item.title == "package.json")
        );
        assert!(
            catalog
                .search("pi")
                .iter()
                .all(|result| result.item.title != "package.json")
        );
        assert!(
            catalog
                .search("pj")
                .iter()
                .all(|result| result.item.title != "package.json")
        );
    }

    #[test]
    fn short_latin_terms_do_not_match_interior_title_noise_or_process_metadata() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: 9205,
            name: "Mapping".into(),
            path: PathBuf::from(r"C:\Apps\Mapping.exe"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        catalog.set_processes(vec![
            ProcessEntry {
                pid: 4321,
                name: "WUDFHost.exe".into(),
            },
            ProcessEntry {
                pid: 8765,
                name: "wslservice.exe".into(),
            },
        ]);

        let results = catalog.search("pi");
        assert!(results.iter().all(|result| result.item.title != "Mapping"));
        assert!(results.iter().all(|result| result.item.group != "进程"));
        assert!(
            catalog
                .search("ex")
                .iter()
                .all(|result| result.item.group != "进程")
        );
        assert!(
            catalog
                .search("wudf")
                .iter()
                .any(|result| result.item.title == "WUDFHost.exe")
        );
    }

    #[test]
    fn name_prefix_outranks_word_initials_and_priority_order_is_configurable() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![AppEntry {
            id: 9201,
            name: "Pipit".into(),
            path: PathBuf::from(r"C:\Apps\Pipit.exe"),
            group: "Start Menu".into(),
            icon: None,
        }]);
        catalog.set_files(vec![FileEntry {
            id: 9202,
            name: "profile_info.txt".into(),
            path: PathBuf::from(r"C:\Users\Test\profile_info.txt"),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);

        let results = catalog.search("pi");
        let pipit = results
            .iter()
            .position(|result| result.item.title == "Pipit")
            .expect("pipit app should match");
        let profile = results
            .iter()
            .position(|result| result.item.title.starts_with("profile_info"))
            .expect("profile_info file should match");
        assert!(
            pipit < profile,
            "name prefix should outrank word initials: {results:?}"
        );

        let mut settings = AppSettings::default();
        settings.match_priority = vec![
            MatchPriorityRule::WordInitials,
            MatchPriorityRule::Prefix,
            MatchPriorityRule::Exact,
            MatchPriorityRule::KeywordExact,
            MatchPriorityRule::PinyinFull,
            MatchPriorityRule::PinyinInitials,
            MatchPriorityRule::Substring,
            MatchPriorityRule::Keyword,
            MatchPriorityRule::Context,
        ];
        let reordered = catalog.search_with_settings("pi", &Frecency::default(), &settings);
        let pipit = reordered
            .iter()
            .position(|result| result.item.title == "Pipit")
            .expect("pipit app should still match");
        let profile = reordered
            .iter()
            .position(|result| result.item.title.starts_with("profile_info"))
            .expect("profile_info file should still match");
        assert!(
            profile < pipit,
            "word initials should outrank name prefix after reordering: {reordered:?}"
        );
    }

    #[test]
    fn multi_word_latin_apps_use_fragments_and_word_initials_only() {
        let mut catalog = Catalog::new();
        catalog.set_apps(vec![
            AppEntry {
                id: 9101,
                name: "Clash Verge".into(),
                path: PathBuf::from(r"C:\Apps\Clash Verge.exe"),
                group: "Start Menu".into(),
                icon: None,
            },
            AppEntry {
                id: 9102,
                name: "微信".into(),
                path: PathBuf::from(r"C:\Apps\WeChat.exe"),
                group: "Start Menu".into(),
                icon: None,
            },
        ]);

        for query in ["cl", "ver", "ge", "cv"] {
            assert!(
                catalog
                    .search(query)
                    .iter()
                    .any(|result| result.item.title == "Clash Verge"),
                "{query} should find Clash Verge"
            );
        }
        assert!(
            catalog
                .search("ch")
                .iter()
                .all(|result| result.item.title != "Clash Verge")
        );
        assert!(
            catalog
                .search("wechat")
                .iter()
                .any(|result| result.item.title == "微信")
        );
        assert!(
            catalog
                .search("wx")
                .iter()
                .any(|result| result.item.title == "微信")
        );
    }

    #[test]
    fn broad_query_truncates_to_top_two_hundred_in_score_then_id_order() {
        let mut catalog = Catalog::new();
        // Descending ids so later entries must replace earlier heap entries.
        let apps = (0..300u64)
            .map(|index| AppEntry {
                id: 50_300 - index,
                name: format!("Benchmark App {index:03}"),
                path: PathBuf::from(format!(r"C:\Apps\bench-{index}.exe")),
                group: "Start Menu".into(),
                icon: None,
            })
            .collect();
        catalog.set_apps(apps);

        let results = catalog.search("benchmark");
        assert_eq!(results.len(), 200);
        let ids: Vec<u64> = results.iter().map(|result| result.item.id).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted, "equal scores must keep id-ascending order");
        assert_eq!(ids.first(), Some(&50_001));
        assert_eq!(ids.last(), Some(&50_200));
    }

    #[test]
    fn bounded_top_k_keeps_higher_tier_matches_over_low_tier_ones() {
        let mut catalog = Catalog::new();
        let mut apps = Vec::new();
        for index in 0..150u64 {
            apps.push(AppEntry {
                id: 60_000 + index,
                name: format!("alpha app {index:03}"),
                path: PathBuf::from(format!(r"C:\Apps\alpha-{index}.exe")),
                group: "Start Menu".into(),
                icon: None,
            });
        }
        for index in 0..150u64 {
            apps.push(AppEntry {
                id: 61_000 + index,
                name: format!("zzz alpha {index:03}"),
                path: PathBuf::from(format!(r"C:\Apps\zzz-alpha-{index}.exe")),
                group: "Start Menu".into(),
                icon: None,
            });
        }
        catalog.set_apps(apps);

        let results = catalog.search("alpha");
        assert_eq!(results.len(), 200);
        let prefix_count = results
            .iter()
            .filter(|result| result.item.title.starts_with("alpha"))
            .count();
        assert_eq!(
            prefix_count, 150,
            "all higher-tier name-prefix matches must survive truncation"
        );
        let mut substring_ids: Vec<u64> = results
            .iter()
            .filter(|result| !result.item.title.starts_with("alpha"))
            .map(|result| result.item.id)
            .collect();
        substring_ids.sort_unstable();
        assert_eq!(substring_ids.len(), 50);
        assert_eq!(substring_ids.first(), Some(&61_000));
        assert_eq!(substring_ids.last(), Some(&61_049));
    }

    #[test]
    fn bounded_top_k_search_matches_naive_full_scan_reference() {
        use pipit_protocol::view::LauncherItem;

        fn item(id: u64, title: &str, group: &str) -> LauncherItem {
            LauncherItem {
                id,
                title: title.to_owned(),
                subtitle: String::new(),
                description: String::new(),
                group: group.to_owned(),
                icon_text: "T".to_owned(),
                icon_kind: "text".to_owned(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            }
        }

        fn command(
            id: u64,
            title: &str,
            group: &str,
            action: Action,
            keywords: &[&str],
            priority: u8,
        ) -> super::Command {
            let mut keyword_table = super::KeywordTable::default();
            super::Command::new(
                item(id, title, group),
                action,
                keywords,
                &mut keyword_table,
                priority,
            )
        }

        fn reference_ids(
            catalog: &Catalog,
            query: &str,
            frecency: &Frecency,
            settings: &AppSettings,
        ) -> Vec<u64> {
            let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
            let has_frecency = !frecency.is_empty();
            let priority = &settings.match_priority;
            let rule_count = priority.len() as i32;
            let mut matched: Vec<(i32, u32, &super::Command)> = Vec::new();
            let mut order = 0u32;
            for candidate in catalog
                .commands
                .iter()
                .filter(|command| catalog.command_allowed_in_search(command, settings))
                .chain(catalog.apps.iter().filter(|_| settings.plugins.apps))
                .chain(catalog.plugin_commands.iter())
                .chain(catalog.files.iter().filter(|_| settings.plugins.files))
                .chain(catalog.windows.iter().filter(|_| settings.plugins.windows))
                .chain(
                    catalog
                        .processes
                        .iter()
                        .filter(|_| settings.plugins.processes),
                )
            {
                let candidate_order = order;
                order = order.wrapping_add(1);
                if !catalog.command_visible(candidate) {
                    continue;
                }
                let mut score = i32::from(candidate.priority)
                    + if has_frecency {
                        frecency.search_boost(candidate.item.id)
                    } else {
                        0
                    };
                let mut all_terms = true;
                for term_text in &terms {
                    let term = super::QueryTerm::new(term_text.as_str());
                    let mut term_matched = false;
                    for (position, rule) in priority.iter().enumerate() {
                        if let Some(detail) = super::match_rule_detail(candidate, *rule, &term) {
                            score += (rule_count - position as i32)
                                .saturating_mul(super::RULE_TIER)
                                .saturating_add(detail);
                            term_matched = true;
                            break;
                        }
                    }
                    if !term_matched {
                        all_terms = false;
                        break;
                    }
                }
                if !all_terms {
                    continue;
                }
                if matches!(candidate.action, Action::FocusWindow(_)) {
                    score -= super::WINDOW_DEMOTION;
                } else if matches!(candidate.action, Action::TerminateProcess { .. }) {
                    score -= super::PROCESS_DEMOTION;
                }
                matched.push((score, candidate_order, candidate));
            }
            matched.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then(left.2.item.id.cmp(&right.2.item.id))
                    .then(left.1.cmp(&right.1))
            });
            matched.truncate(super::MAX_RESULTS);
            let mut adjusted: Vec<(i64, &super::Command)> = matched
                .into_iter()
                .map(|(score, _, candidate)| {
                    (
                        i64::from(score)
                            + super::rank_adjust(candidate)
                            + super::quality_bonus(candidate),
                        candidate,
                    )
                })
                .collect();
            adjusted.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then(left.1.item.id.cmp(&right.1.item.id))
            });
            adjusted
                .into_iter()
                .map(|(_, candidate)| candidate.item.id)
                .collect()
        }

        let mut catalog = Catalog::new();
        catalog.commands.clear();
        catalog.apps.clear();
        catalog.files.clear();
        catalog.windows.clear();
        catalog.processes.clear();
        catalog.plugin_commands.clear();

        // 300 equal-score ties at the 200-item cutoff (descending ids so the
        // bounded heap must replace entries).
        for index in 0..300u64 {
            catalog.apps.push(command(
                50_000 - index,
                &format!("Benchmark App {index:03}"),
                "应用",
                Action::OpenPath(PathBuf::from(format!(r"C:\Apps\bench-{index}.exe"))),
                &[],
                35,
            ));
        }
        // Multi-term and mixed keyword/pinyin candidates, including
        // demoted windows/processes near the cutoff.
        for index in 0..240u64 {
            catalog.commands.push(command(
                70_000 + index,
                &format!("alpha beta {index:03}"),
                "工具",
                Action::CopyText("x".into()),
                &["json", "tool"],
                (index % 10) as u8,
            ));
            catalog.commands.push(command(
                71_000 + index,
                &format!("beta alpha {index:03}"),
                "工具",
                Action::OpenJsonTool,
                &["json"],
                (index % 7) as u8,
            ));
            catalog.windows.push(command(
                72_000 + index,
                &format!("Window alpha {index:03}"),
                "窗口",
                Action::FocusWindow(index as isize + 1),
                &["window"],
                28,
            ));
            catalog.processes.push(command(
                73_000 + index,
                &format!("Process alpha {index:03}"),
                "进程",
                Action::TerminateProcess {
                    pid: index as u32 + 1,
                    name: format!("alpha-{index}"),
                },
                &["process", "alpha"],
                30,
            ));
        }
        catalog.commands.push(command(
            80_001,
            "微信 开发者",
            "工具",
            Action::CopyText("wx".into()),
            &["weixin", "dev"],
            40,
        ));
        catalog.commands.push(command(
            80_002,
            "开发 微信",
            "系统",
            Action::OpenUri("https://example.invalid".into()),
            &[],
            20,
        ));
        catalog.commands.push(command(
            80_003,
            "ΣΟΦΙΑ",
            "工具",
            Action::CopyText("s".into()),
            &[],
            10,
        ));
        catalog.commands.push(command(
            80_004,
            "İstanbul",
            "工具",
            Action::CopyText("i".into()),
            &[],
            10,
        ));
        catalog.commands.push(command(
            80_005,
            "Straße",
            "应用",
            Action::OpenPath(PathBuf::from(r"C:\Apps\strasse.exe")),
            &[],
            15,
        ));
        catalog.commands.push(command(
            80_006,
            "Pipit",
            "系统",
            Action::OpenSettings,
            &[],
            25,
        ));
        catalog.commands.push(command(
            80_007,
            "Settings",
            "工具",
            Action::OpenMonitor,
            &[],
            25,
        ));
        catalog.commands.push(command(
            80_008,
            "Launch Alpha",
            "工具",
            Action::Launch("alpha"),
            &["alpha"],
            12,
        ));
        catalog.commands.push(command(
            80_009,
            "Json Alpha",
            "工具",
            Action::OpenJsonTool,
            &["alpha"],
            10,
        ));

        let mut frecency = Frecency::default();
        for id in [50_250, 70_005, 71_007, 80_002, 80_005, 80_007] {
            frecency.record(id);
            frecency.record(id);
        }
        let mut settings = AppSettings::default();
        settings.plugins.web_search = false;

        for query in [
            "benchmark",
            "alpha beta",
            "wx 开发",
            "开发 wx",
            "pi",
            "json",
            "alpha",
            "window alpha",
            "proc alpha",
            "ΣΟΦΙΑ",
            "σοφια",
            "İstanbul",
            "istanbul",
            "straße",
            "settings",
        ] {
            let expected = reference_ids(&catalog, query, &frecency, &settings);
            let actual: Vec<u64> = catalog
                .search_with_settings(query, &frecency, &settings)
                .into_iter()
                .map(|result| result.item.id)
                .collect();
            assert_eq!(actual, expected, "bounded top-k diverged for {query:?}");
        }
    }

    #[test]
    fn short_latin_queries_match_file_stem_even_when_display_name_differs() {
        let mut catalog = Catalog::new();
        catalog.set_files(vec![FileEntry {
            id: 51_001,
            name: "报告.docx".into(),
            path: PathBuf::from(r"C:\Users\Test\report.docx"),
            group: "Documents".into(),
            is_directory: false,
            icon: None,
        }]);

        let results = catalog.search("re");
        assert!(
            results.iter().any(|result| result.item.id == 51_001),
            "short Latin term must match the indexed file stem: {results:?}"
        );
    }

    #[test]
    fn host_context_targets_attach_only_to_host_file_and_folder_results() {
        use crate::context_actions::{HOST_SOURCE_FILES, HOST_SOURCE_PATH, HostContextKind};

        let root = std::env::temp_dir().join(format!("pipit-host-target-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder_path = root.join("folder");
        std::fs::create_dir_all(&folder_path).unwrap();
        let file_path = root.join("report.txt");
        std::fs::write(&file_path, b"hello").unwrap();
        let appended_path = root.join("appended.txt");
        std::fs::write(&appended_path, b"appended").unwrap();

        let mut catalog = Catalog::new();
        catalog.set_files(vec![
            FileEntry {
                id: 7001,
                name: "report.txt".into(),
                path: file_path.clone(),
                group: "桌面".into(),
                is_directory: false,
                icon: None,
            },
            FileEntry {
                id: 7002,
                name: "folder".into(),
                path: folder_path.clone(),
                group: "桌面".into(),
                is_directory: true,
                icon: None,
            },
        ]);

        let file_result = catalog
            .search("report")
            .into_iter()
            .find(|result| result.item.id == 7001)
            .expect("file result");
        let file_target = catalog
            .host_context_target_for(&file_result)
            .expect("host file target");
        assert_eq!(file_target.result_key, 7001);
        assert_eq!(file_target.path, file_path.to_string_lossy());
        assert_eq!(file_target.kind, HostContextKind::File);
        assert_eq!(file_target.source, HOST_SOURCE_FILES);

        let folder_result = catalog
            .search("folder")
            .into_iter()
            .find(|result| result.item.id == 7002)
            .expect("folder result");
        let folder_target = catalog
            .host_context_target_for(&folder_result)
            .expect("host folder target");
        assert_eq!(folder_target.kind, HostContextKind::Folder);
        assert_eq!(folder_target.source, HOST_SOURCE_FILES);

        let direct_file = catalog
            .search(&file_path.to_string_lossy())
            .into_iter()
            .find(|result| result.item.group == "路径")
            .expect("direct file path result");
        let direct_file_target = catalog
            .host_context_target_for(&direct_file)
            .expect("direct file target");
        assert_eq!(direct_file_target.result_key, direct_file.item.id);
        assert_eq!(direct_file_target.kind, HostContextKind::File);
        assert_eq!(direct_file_target.source, HOST_SOURCE_PATH);

        let direct_folder = catalog
            .search(&folder_path.to_string_lossy())
            .into_iter()
            .find(|result| result.item.group == "路径")
            .expect("direct folder path result");
        assert_eq!(
            catalog
                .host_context_target_for(&direct_folder)
                .expect("direct folder target")
                .kind,
            HostContextKind::Folder
        );

        let mut content_hit = direct_file.clone();
        content_hit.item.id = 7003;
        content_hit.item.group = "文件内容".into();
        content_hit.telemetry_id = None;
        content_hit.action = Action::OpenPath(file_path.clone());
        content_hit.plugin_id = None;
        let content_target = catalog
            .host_context_target_for(&content_hit)
            .expect("content hit target");
        assert_eq!(content_target.kind, HostContextKind::File);
        assert_eq!(content_target.source, HOST_SOURCE_FILES);

        catalog.append_files(vec![FileEntry {
            id: 7006,
            name: "appended.txt".into(),
            path: appended_path.clone(),
            group: "桌面".into(),
            is_directory: false,
            icon: None,
        }]);
        let appended_result = catalog
            .search("appended")
            .into_iter()
            .find(|result| result.item.id == 7006)
            .expect("appended file result");
        assert_eq!(
            catalog
                .host_context_target_for(&appended_result)
                .expect("appended target")
                .path,
            appended_path.to_string_lossy()
        );

        let mut plugin_result = file_result.clone();
        plugin_result.plugin_id = Some("com.example.plugin".into());
        assert!(catalog.host_context_target_for(&plugin_result).is_none());

        catalog.set_apps(vec![AppEntry {
            id: 7004,
            name: "Host App Target".into(),
            path: file_path.clone(),
            group: "Test".into(),
            icon: None,
        }]);
        let app_result = catalog
            .search("Host App Target")
            .into_iter()
            .find(|result| result.item.id == 7004)
            .expect("app result");
        assert!(catalog.host_context_target_for(&app_result).is_none());

        let url_result = catalog
            .search("https://example.com/path")
            .into_iter()
            .find(|result| result.item.group == "网页")
            .expect("url result");
        assert!(catalog.host_context_target_for(&url_result).is_none());
        let command_result = catalog
            .search("性能监控")
            .into_iter()
            .find(|result| matches!(result.action, Action::OpenMonitor))
            .expect("command result");
        assert!(catalog.host_context_target_for(&command_result).is_none());
        let mut window_result = file_result.clone();
        window_result.plugin_id = None;
        window_result.action = Action::FocusWindow(1);
        window_result.item.id = 7007;
        window_result.item.group = "窗口".into();
        assert!(catalog.host_context_target_for(&window_result).is_none());
        let mut process_result = file_result.clone();
        process_result.plugin_id = None;
        process_result.action = Action::TerminateProcess {
            pid: 1,
            name: "demo".into(),
        };
        process_result.item.id = 7008;
        process_result.item.group = "进程".into();
        assert!(catalog.host_context_target_for(&process_result).is_none());

        let mut invalid_catalog = Catalog::new();
        let parent_path = root.join("folder").join("..").join("report.txt");
        invalid_catalog.set_files(vec![
            FileEntry {
                id: 7010,
                name: "report-relative.txt".into(),
                path: PathBuf::from("relative/report.txt"),
                group: "桌面".into(),
                is_directory: false,
                icon: None,
            },
            FileEntry {
                id: 7011,
                name: "report-parent.txt".into(),
                path: parent_path,
                group: "桌面".into(),
                is_directory: false,
                icon: None,
            },
        ]);
        let invalid_results = invalid_catalog.search("report");
        for id in [7010u64, 7011] {
            let result = invalid_results
                .iter()
                .find(|result| result.item.id == id)
                .unwrap_or_else(|| panic!("invalid file result {id} should still be searchable"));
            assert!(
                invalid_catalog.host_context_target_for(result).is_none(),
                "invalid host path must not produce a target"
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn command_and_search_text_layout_stay_compact() {
        assert_eq!(std::mem::size_of::<super::SearchText>(), 240);
        assert_eq!(std::mem::size_of::<super::Command>(), 800);
    }

    #[test]
    fn identical_keywords_share_one_interned_entry() {
        use std::sync::Arc;

        let mut catalog = Catalog::new();
        catalog.set_apps(vec![
            AppEntry {
                id: 1,
                name: "Alpha".into(),
                path: PathBuf::from("C:/PipitTest/alpha.lnk"),
                group: "应用".into(),
                icon: None,
            },
            AppEntry {
                id: 2,
                name: "Beta".into(),
                path: PathBuf::from("C:/PipitTest/beta.lnk"),
                group: "应用".into(),
                icon: None,
            },
        ]);
        assert_eq!(catalog.apps.len(), 2);
        let left = &catalog.apps[0].keywords;
        let right = &catalog.apps[1].keywords;
        assert_eq!(left.len(), right.len());
        for (one, other) in left.iter().zip(right.iter()) {
            assert!(
                Arc::ptr_eq(one, other),
                "identical keywords must share one entry"
            );
        }
    }

    /// Manual release-only probe for the per-field cost of the built catalog.
    /// Run with:
    /// `cargo test --release -p pipit-kernel --locked command_memory_probe -- --ignored --nocapture`
    #[test]
    #[ignore = "builds a 20000-entry synthetic catalog to measure per-field memory"]
    fn command_memory_probe() {
        use std::collections::BTreeSet;
        use std::mem::size_of;
        use std::sync::Arc;

        const APP_BASES: &[&str] = &["系统设置", "代码编辑器", "Edge Lite", "Notes"];
        const APP_VARIANTS: &[&str] = &["", "Pro", "企业版"];
        const FILE_CJK_STEMS: &[&str] = &["项目计划", "季度报告", "会议纪要", "设计文档"];
        const FILE_CJK_EXTS: &[&str] = &[".md", ".txt", ".docx", ".pdf", ".xlsx", ".pptx"];
        const FILE_CJK_GROUPS: &[&str] = &["桌面", "文档", "下载"];
        const FILE_LATIN_STEMS: &[&str] = &["main", "readme", "config", "notes"];
        const FILE_LATIN_EXTS: &[&str] = &[
            ".rs", ".ts", ".json", ".toml", ".md", ".py", ".css", ".html", ".sql", ".tsx",
        ];
        const FILE_LATIN_GROUPS: &[&str] = &["Desktop", "Documents", "Downloads"];

        let mut catalog = Catalog::new();
        let apps = (0..4_000)
            .map(|index| AppEntry {
                id: (1_u64 << 63) | index as u64,
                name: format!(
                    "{} {} {:04}",
                    APP_BASES[index % APP_BASES.len()],
                    APP_VARIANTS[(index / APP_BASES.len()) % APP_VARIANTS.len()],
                    index + 1
                ),
                path: PathBuf::from(format!(
                    "C:\\PipitProbe\\Programs\\app-{:05}.lnk",
                    index + 1
                )),
                group: "Programs".to_owned(),
                icon: None,
            })
            .collect();
        catalog.set_apps(apps);
        let files = (0..16_000)
            .map(|index| {
                let chinese = index % 2 == 0;
                let (stem, extension, group) = if chinese {
                    (
                        FILE_CJK_STEMS[index % FILE_CJK_STEMS.len()],
                        FILE_CJK_EXTS[(index / 3) % FILE_CJK_EXTS.len()],
                        FILE_CJK_GROUPS[index % FILE_CJK_GROUPS.len()],
                    )
                } else {
                    (
                        FILE_LATIN_STEMS[index % FILE_LATIN_STEMS.len()],
                        FILE_LATIN_EXTS[index % FILE_LATIN_EXTS.len()],
                        FILE_LATIN_GROUPS[index % FILE_LATIN_GROUPS.len()],
                    )
                };
                let name = format!("{stem}-{:05}{extension}", index + 1);
                FileEntry {
                    id: index as u64 + 1,
                    path: PathBuf::from(format!("C:\\PipitProbe\\Files\\{group}\\{name}")),
                    name,
                    group: group.to_owned(),
                    is_directory: false,
                    icon: None,
                }
            })
            .collect();
        catalog.set_files(files);

        let mut keyword_entries = 0usize;
        let mut keyword_instances = 0usize;
        let mut keyword_capacity = 0usize;
        let mut keyword_string_bytes = 0usize;
        let mut unique_keywords: BTreeSet<String> = BTreeSet::new();
        let mut unique_keyword_texts: BTreeSet<String> = BTreeSet::new();
        let mut unique_keyword_entries: BTreeSet<usize> = BTreeSet::new();
        let all_commands: Vec<&super::Command> = catalog
            .commands
            .iter()
            .chain(catalog.apps.iter())
            .chain(catalog.files.iter())
            .chain(catalog.windows.iter())
            .chain(catalog.processes.iter())
            .chain(catalog.plugin_commands.iter())
            .collect();
        for command in &all_commands {
            keyword_entries += command.keywords.len();
            keyword_instances += command.keywords.len();
            keyword_capacity += command.keywords.capacity();
            for keyword in &command.keywords {
                unique_keyword_entries.insert(Arc::as_ptr(keyword) as usize);
                unique_keywords.insert(keyword.text.clone());
                unique_keyword_texts.insert(keyword.search.full().to_owned());
                keyword_string_bytes += keyword.search.full().len()
                    + keyword.search.initials().len()
                    + keyword.search.word_initials().len()
                    + keyword.search.pinyin_full().len()
                    + keyword.search.pinyin_initials().len()
                    + keyword.search.short_word_initials().len()
                    + keyword.search.latin_text().len();
            }
        }
        println!("commands {}", all_commands.len());
        println!("size_of::<Command>() {}", size_of::<super::Command>());
        println!("size_of::<SearchText>() {}", size_of::<super::SearchText>());
        println!("keywords entries (len sum) {keyword_entries}");
        println!("keywords instances (len sum) {keyword_instances}");
        println!("keywords capacity sum {keyword_capacity}");
        println!("unique keywords {}", unique_keywords.len());
        println!("unique keyword_search texts {}", unique_keyword_texts.len());
        println!(
            "unique interned keyword entries (Arc identity) {}",
            unique_keyword_entries.len()
        );
        println!(
            "Command struct bytes {}",
            all_commands.len() * size_of::<super::Command>()
        );
        println!(
            "keywords vec bytes {}",
            keyword_capacity * size_of::<std::sync::Arc<super::KeywordEntry>>()
        );
        println!("keyword_search string bytes {keyword_string_bytes}");
    }
}
