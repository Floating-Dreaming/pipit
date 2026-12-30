//! Renders the launcher UI off-screen to a PNG so the visual design can be
//! reviewed without an interactive desktop session.
//!
//! Usage:
//!   cargo run -p pipit-ui --example render_preview -- <out.png> [query] [theme] ...
//!   cargo run -p pipit-ui --example render_preview -- search-field [out-dir]

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use pipit_ui::{
    LauncherAction, LauncherRow, LauncherUi, PageAction, PageBlock, PageDiffLine, PageRow,
    PipitSettings, SearchScopeChip, SettingsFolderRow, SettingsInstalledPluginRow,
    SettingsPluginRow, SettingsPluginSettingRow, SettingsQuickLinkRow, SettingsScopeRow,
    SettingsThemeRow, Theme,
};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, SharedString, VecModel};

const WIDTH: u32 = 720;
const HEIGHT: u32 = 490;

thread_local! {
    static PREVIEW_CLOCK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

struct PreviewPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for PreviewPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        PREVIEW_CLOCK.with(Cell::get)
    }
}

fn settle_animations() {
    PREVIEW_CLOCK.with(|clock| clock.set(clock.get() + Duration::from_millis(200)));
    slint::platform::update_timers_and_animations();
}

fn render_to_png(window: &MinimalSoftwareWindow, width: u32, height: u32, out: &Path) {
    settle_animations();
    let mut buffer = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
    let mut drawn = false;
    for _ in 0..4 {
        window.request_redraw();
        drawn |= window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
    }
    assert!(drawn, "nothing was rendered");

    let mut image = image::RgbaImage::new(width, height);
    for (pixel, src) in image.pixels_mut().zip(buffer.iter()) {
        *pixel = image::Rgba([src.red, src.green, src.blue, src.alpha]);
    }
    image.save(out).unwrap();
    println!("wrote {} ({}x{})", out.display(), width, height);
}

fn sample_rows(selected: usize) -> Vec<LauncherRow> {
    let data = [
        ("Visual Studio Code", "Code.exe", "Application", "VS", 0),
        ("Google Chrome", "chrome.exe", "Application", "C", 1),
        ("Windows Terminal", "wt.exe", "Application", ">_", 4),
        ("打开记事本", "快速记录文本与便签", "应用", "记", 3),
        ("Calculator", "calc.exe", "Application", "=", 2),
        ("Notepad", "notepad.exe", "Application", "N", 3),
        ("Pipit", "pipit.exe", "Application", "P", 0),
        (
            "Open Downloads",
            "C:\\Users\\Yang\\Downloads",
            "Folder",
            "D",
            2,
        ),
        (
            "Search Google for \"pipit\"",
            "Search the web",
            "Web",
            "G",
            0,
        ),
        ("Open Windows Settings", "ms-settings:", "Command", "S", 5),
    ];
    data.iter()
        .enumerate()
        .map(
            |(index, (title, subtitle, group, glyph, accent))| LauncherRow {
                title: SharedString::from(*title),
                subtitle: SharedString::from(*subtitle),
                description: SharedString::from(""),
                group: SharedString::from(*group),
                icon_text: SharedString::from(*glyph),
                icon_kind: SharedString::from(match *group {
                    "Application" => "app",
                    "Folder" => "folder",
                    "Web" => "web",
                    _ => "command",
                }),
                icon: slint::Image::default(),
                has_icon: false,
                accent: *accent,
                shortcut: SharedString::from(match index {
                    0 => "打开",
                    7 => "打开",
                    8 => "Enter",
                    _ => "",
                }),
                selected: index == selected,
                is_header: false,
            },
        )
        .collect()
}

fn page_action(
    key: &str,
    label: &str,
    primary: bool,
    danger: bool,
    align_right: bool,
) -> PageAction {
    PageAction {
        key: key.into(),
        label: label.into(),
        primary,
        danger,
        align_right,
    }
}

fn page_row(
    id: i32,
    title: &str,
    subtitle: &str,
    icon_kind: &str,
    selected: bool,
    pinned: bool,
) -> PageRow {
    let (icon_text, accent) = match icon_kind {
        "clipboard" => ("剪", 4),
        "window" => ("窗", 5),
        _ => ("页", 0),
    };
    PageRow {
        id,
        title: title.into(),
        subtitle: subtitle.into(),
        icon_kind: icon_kind.into(),
        icon_text: icon_text.into(),
        accent,
        selected,
        pinned,
        previewable: subtitle.starts_with("长文本") || title.starts_with("图片"),
        icon: slint::Image::default(),
        has_icon: false,
    }
}

fn apply_page_preview(ui: &LauncherUi, demo: &str) {
    ui.set_page_open(true);
    ui.set_page_output_is_error(false);
    ui.set_page_selected_row(-1);
    match demo {
        "page-json" => {
            let input =
                r#"{"name":"Pipit","version":"0.1.0","features":["搜索","计算","窗口管理"]}"#;
            let output = "{\n  \"name\": \"Pipit\",\n  \"version\": \"0.1.0\",\n  \"features\": [\n    \"搜索\",\n    \"计算\",\n    \"窗口管理\"\n  ]\n}";
            ui.set_page_kind("json".into());
            ui.set_page_title("JSON 工具".into());
            ui.set_page_subtitle("本地处理 · 不上传内容 · 校验、格式化、压缩、转义与去转义".into());
            ui.set_page_input_a(input.into());
            ui.set_page_output(output.into());
            ui.set_page_placeholder_a("在此粘贴 JSON，或点击「读取文件」载入 UTF-8 文本…".into());
            ui.set_page_primary_key("format".into());
            ui.set_page_status("校验通过 · 已格式化 · 81 字符 · 7 行".into());
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("format", "格式化", true, false, false),
                page_action("minify", "压缩", false, false, false),
                page_action("validate", "校验", false, false, false),
                page_action("escape", "转义", false, false, false),
                page_action("unescape", "去转义", false, false, false),
                page_action("pick_file", "读取文件", false, false, true),
                page_action("clear", "清空", false, false, true),
                page_action("copy", "复制结果", false, false, true),
            ])));
        }
        "page-diff" => {
            let left = "theme = dark\nradius = 8\nshadow = false\nlayout = compact\nfont = yahei";
            let right = "theme = dark\nradius = 12\nshadow = true\nlayout = comfortable\nfont = yahei\naccent = blue";
            let lines = [
                ("", "", "", "--- a/original", "meta"),
                ("", "", "", "+++ b/modified", "meta"),
                ("", "", "@@", "@@ -1,5 +1,6 @@", "hunk"),
                ("1", "1", " ", "theme = dark", "context"),
                ("2", "", "-", "radius = 8", "removed"),
                ("3", "", "-", "shadow = false", "removed"),
                ("4", "", "-", "layout = compact", "removed"),
                ("", "2", "+", "radius = 12", "added"),
                ("", "3", "+", "shadow = true", "added"),
                ("", "4", "+", "layout = comfortable", "added"),
                ("5", "5", " ", "font = yahei", "context"),
                ("", "6", "+", "accent = blue", "added"),
            ]
            .into_iter()
            .map(|(old_line, new_line, marker, text, tone)| PageDiffLine {
                old_line: old_line.into(),
                new_line: new_line.into(),
                marker: marker.into(),
                text: text.into(),
                tone: tone.into(),
            })
            .collect::<Vec<_>>();
            ui.set_page_kind("diff".into());
            ui.set_page_title("文本 / 文件 Diff".into());
            ui.set_page_subtitle("git diff 统一差异视图 · 双栏行号 · 复制输出标准 patch".into());
            ui.set_page_input_a(left.into());
            ui.set_page_input_b(right.into());
            ui.set_page_placeholder_a("粘贴原始文本，或点击「读取原文」选择文件…".into());
            ui.set_page_placeholder_b("粘贴对比文本，或点击「读取对比」选择文件…".into());
            ui.set_page_primary_key("compare".into());
            ui.set_page_status("对比完成 · 新增 4 行 · 删除 3 行".into());
            ui.set_page_diff_added(4);
            ui.set_page_diff_removed(3);
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("compare", "对比", true, false, false),
                page_action("pick_left", "读取原文", false, false, true),
                page_action("pick_right", "读取对比", false, false, true),
                page_action("clear", "清空", false, false, true),
                page_action("copy", "复制 Patch", false, false, true),
            ])));
            ui.set_page_diff_lines(ModelRc::new(VecModel::from(lines)));
        }
        "page-clipboard" => {
            ui.set_page_kind("clipboard".into());
            ui.set_page_title("剪贴板历史".into());
            ui.set_page_subtitle("4 条文本 · 1 张图片 · 仅内存 · 退出清空".into());
            ui.set_page_placeholder_filter("筛选剪贴板内容…".into());
            ui.set_page_note("Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".into());
            ui.set_page_status("共 5 条 · Enter 复制 · 右键固定或取消固定".into());
            ui.set_page_persist_enabled(false);
            ui.set_page_preview_has_image(false);
            ui.set_page_preview_image(slint::Image::default());
            ui.set_page_preview_open(false);
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("unpin_all", "取消全部固定", false, false, true),
                page_action("clear", "清空历史", false, true, true),
            ])));
            ui.set_page_rows(ModelRc::new(VecModel::from(vec![
                page_row(
                    13,
                    "git status && cargo test --workspace",
                    "35 字符 · 1 行",
                    "clipboard",
                    true,
                    true,
                ),
                page_row(
                    12,
                    "第一行 ⏎ 第二行短文本直接展示",
                    "17 字符 · 2 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    11,
                    "Pipit 剪贴板长文本只显示首行摘要并在点击时弹出窗口预览…",
                    "长文本 · 268 字符 · 6 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    10,
                    "https://github.com/openai/codex",
                    "31 字符 · 1 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    9,
                    "图片 1280 × 720",
                    "图片 · 28.0 KB",
                    "clipboard",
                    false,
                    false,
                ),
            ])));
            ui.set_page_blocks(ModelRc::new(VecModel::from(vec![
                PageBlock {
                    kind: "key_value".into(),
                    label: "摘要".into(),
                    title: String::new().into(),
                    text: "35 字符 · 1 行 · 已固定".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "paragraph".into(),
                    label: "全文预览".into(),
                    title: String::new().into(),
                    text: "git status && cargo test --workspace".into(),
                    tone: String::new().into(),
                    copyable: true,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
            ])));
            ui.set_page_selected_row(0);
        }
        "page-clipboard-preview" => {
            ui.set_page_kind("clipboard".into());
            ui.set_page_title("剪贴板历史".into());
            ui.set_page_subtitle("4 条文本 · 1 张图片 · 已开启持久保存".into());
            ui.set_page_placeholder_filter("筛选剪贴板内容…".into());
            ui.set_page_note("Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".into());
            ui.set_page_status("共 5 条 · Enter 复制 · 右键固定或取消固定".into());
            ui.set_page_persist_enabled(true);
            ui.set_page_preview_has_image(false);
            ui.set_page_preview_image(slint::Image::default());
            ui.set_page_preview_open(true);
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("unpin_all", "取消全部固定", false, false, true),
                page_action("clear", "清空历史", false, true, true),
            ])));
            ui.set_page_rows(ModelRc::new(VecModel::from(vec![
                page_row(
                    12,
                    "第一行 ⏎ 第二行短文本直接展示",
                    "17 字符 · 2 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    11,
                    "Pipit 剪贴板长文本只显示首行摘要并在点击时弹出窗口预览…",
                    "长文本 · 268 字符 · 6 行",
                    "clipboard",
                    true,
                    true,
                ),
                page_row(
                    10,
                    "https://github.com/openai/codex",
                    "31 字符 · 1 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    9,
                    "图片 1280 × 720",
                    "图片 · 28.0 KB",
                    "clipboard",
                    false,
                    false,
                ),
            ])));
            ui.set_page_blocks(ModelRc::new(VecModel::from(vec![
                PageBlock {
                    kind: "key_value".into(),
                    label: "摘要".into(),
                    title: String::new().into(),
                    text: "268 字符 · 6 行 · 已固定".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "paragraph".into(),
                    label: "全文预览".into(),
                    title: String::new().into(),
                    text: "Pipit 剪贴板长文本只显示首行摘要并在点击时弹出窗口预览。\n\n这里展示更长的正文内容，保留换行并支持滚动查看。\n第三行：预览弹窗只在需要时出现，列表保持单列简洁。\n第四行：复制并关闭会直接写回系统剪贴板。\n第五行：按 Esc 可关闭预览回到列表。\n第六行：短文本不会弹出此窗口。".into(),
                    tone: String::new().into(),
                    copyable: true,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
            ])));
            ui.set_page_selected_row(1);
        }
        "page-clipboard-empty" => {
            ui.set_page_kind("clipboard".into());
            ui.set_page_title("剪贴板历史".into());
            ui.set_page_subtitle("0 条文本 · 0 张图片 · 仅内存 · 退出清空".into());
            ui.set_page_placeholder_filter("筛选剪贴板内容…".into());
            ui.set_page_note("Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".into());
            ui.set_page_status("暂无记录 · 在任意应用复制文本或图片后会自动出现".into());
            ui.set_page_persist_enabled(false);
            ui.set_page_preview_has_image(false);
            ui.set_page_preview_open(false);
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![page_action(
                "clear",
                "清空历史",
                false,
                true,
                true,
            )])));
        }
        "page-dynamic-detail" => {
            ui.set_page_kind("plugin_dynamic_detail".into());
            ui.set_page_title("你好 → Hello".into());
            ui.set_page_subtitle("翻译 · 来自插件「翻译」".into());
            ui.set_page_primary_key("detail-action-0".into());
            ui.set_page_status("翻译 · Esc 返回".into());
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("detail-action-0", "复制译文", true, false, false),
                page_action("detail-action-1", "切换语种", false, false, false),
                page_action("detail-action-2", "重试", false, false, false),
            ])));
            let blocks = vec![
                PageBlock {
                    kind: "heading".into(),
                    label: String::new().into(),
                    title: String::new().into(),
                    text: "译文".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "paragraph".into(),
                    label: String::new().into(),
                    title: String::new().into(),
                    text: "Hello, welcome to Pipit.".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "key_value".into(),
                    label: "源语言".into(),
                    title: String::new().into(),
                    text: "中文（自动检测）".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "list".into(),
                    label: String::new().into(),
                    title: "可切换语种".into(),
                    text: String::new().into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(vec![
                        SharedString::from("英语"),
                        SharedString::from("日语"),
                        SharedString::from("韩语"),
                    ])),
                },
                PageBlock {
                    kind: "copyable".into(),
                    label: "译文".into(),
                    title: String::new().into(),
                    text: "Hello, welcome to Pipit.".into(),
                    tone: String::new().into(),
                    copyable: true,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "notice".into(),
                    label: String::new().into(),
                    title: String::new().into(),
                    text: "译文由在线服务返回，请核对后使用。".into(),
                    tone: "warning".into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
            ];
            ui.set_page_blocks(ModelRc::new(VecModel::from(blocks)));
        }
        "page-windows" => {
            ui.set_page_kind("windows".into());
            ui.set_page_title("窗口管理".into());
            ui.set_page_subtitle("首方内置原生插件 builtin.windows · 4 个可管理窗口".into());
            ui.set_page_placeholder_filter("筛选窗口标题或进程名…".into());
            ui.set_page_note("Enter 切换 · 右键最大化 · ↑↓ 选择".into());
            ui.set_page_primary_key("maximize".into());
            ui.set_page_status("4 个窗口 · Enter 切换 · 右键最大化".into());
            ui.set_page_actions(ModelRc::new(VecModel::from(vec![
                page_action("maximize", "最大化", true, false, false),
                page_action("minimize", "最小化", false, false, false),
                page_action("restore", "恢复", false, false, false),
                page_action("left", "左半屏", false, false, false),
                page_action("right", "右半屏", false, false, false),
                page_action("top_left", "左上", false, false, false),
                page_action("top_right", "右上", false, false, false),
                page_action("center", "居中", false, false, true),
            ])));
            ui.set_page_rows(ModelRc::new(VecModel::from(vec![
                page_row(
                    1,
                    "Pipit — D:\\code\\pipit",
                    "pipit.exe",
                    "window",
                    true,
                    false,
                ),
                page_row(
                    2,
                    "Visual Studio Code — main.rs",
                    "Code.exe",
                    "window",
                    false,
                    false,
                ),
                page_row(
                    3,
                    "Windows Terminal — PowerShell",
                    "WindowsTerminal.exe",
                    "window",
                    false,
                    false,
                ),
                page_row(
                    4,
                    "Microsoft Edge — Pipit 设计与状态文档",
                    "msedge.exe",
                    "window",
                    false,
                    false,
                ),
            ])));
            ui.set_page_selected_row(0);
        }
        _ => {}
    }
}

fn apply_preview_light_theme(theme: &Theme<'_>, glass: bool) {
    theme.set_is_light(true);
    theme.set_liquid_glass(glass);
    theme.set_panel_bg(slint::Color::from_argb_u8(
        if glass { 0xFA } else { 0xFF },
        0xF8,
        0xF9,
        0xFB,
    ));
    theme.set_panel_bg_bottom(slint::Color::from_argb_u8(
        if glass { 0xFD } else { 0xFF },
        0xF3,
        0xF5,
        0xF8,
    ));
    theme.set_sidebar_bg(slint::Color::from_argb_u8(0xFF, 0xF0, 0xF2, 0xF6));
    theme.set_header_bg(slint::Color::from_argb_u8(0xFF, 0xF8, 0xF9, 0xFB));
    theme.set_footer_bg(slint::Color::from_argb_u8(0xFF, 0xF2, 0xF4, 0xF8));
    theme.set_card_bg(slint::Color::from_argb_u8(0xFF, 0xFF, 0xFF, 0xFF));
    theme.set_card_hover(slint::Color::from_argb_u8(0xFF, 0xF4, 0xF6, 0xFA));
    theme.set_card_border(slint::Color::from_argb_u8(0x0E, 0x0F, 0x17, 0x2A));
    theme.set_input_bg(slint::Color::from_argb_u8(0xFF, 0xFF, 0xFF, 0xFF));
    theme.set_input_border(slint::Color::from_argb_u8(0x18, 0x0F, 0x17, 0x2A));
    theme.set_row_selected(slint::Color::from_argb_u8(0x16, 0x25, 0x63, 0xEB));
    theme.set_row_hover(slint::Color::from_argb_u8(0x0A, 0x0F, 0x17, 0x2A));
    theme.set_pill_bg(slint::Color::from_argb_u8(0x0B, 0x0F, 0x17, 0x2A));
    theme.set_pill_active_bg(slint::Color::from_argb_u8(0x1A, 0x25, 0x63, 0xEB));
    theme.set_pill_active_border(slint::Color::from_argb_u8(0x48, 0x25, 0x63, 0xEB));
    theme.set_panel_border(slint::Color::from_argb_u8(0x18, 0x0F, 0x17, 0x2A));
    theme.set_divider(slint::Color::from_argb_u8(0x0B, 0x0F, 0x17, 0x2A));
    theme.set_glass_rim_top(slint::Color::from_argb_u8(0xCC, 0xFF, 0xFF, 0xFF));
    theme.set_glass_rim_bottom(slint::Color::from_argb_u8(0x12, 0x0F, 0x17, 0x2A));
    theme.set_glass_sheen(slint::Color::from_argb_u8(0x2C, 0xFF, 0xFF, 0xFF));
    theme.set_shadow_color(slint::Color::from_argb_u8(0x52, 0x0F, 0x17, 0x2A));
    theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0x11, 0x18, 0x27));
    theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0x4B, 0x55, 0x63));
    theme.set_text_muted(slint::Color::from_argb_u8(0xFF, 0x6B, 0x72, 0x80));
    theme.set_accent(slint::Color::from_argb_u8(0xFF, 0x25, 0x63, 0xEB));
    theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0x1D, 0x4E, 0xD8));
    theme.set_accent_soft(slint::Color::from_argb_u8(0x14, 0x25, 0x63, 0xEB));
    theme.set_danger_bg(slint::Color::from_argb_u8(0x14, 0xDC, 0x26, 0x26));
    theme.set_danger_hover(slint::Color::from_argb_u8(0x24, 0xDC, 0x26, 0x26));
    theme.set_danger_border(slint::Color::from_argb_u8(0x36, 0xDC, 0x26, 0x26));
    theme.set_danger_text(slint::Color::from_argb_u8(0xFF, 0xB9, 0x1C, 0x1C));
    theme.set_success_text(slint::Color::from_argb_u8(0xFF, 0x04, 0x78, 0x57));
    theme.set_scrollbar_thumb(slint::Color::from_argb_u8(0x00, 0x0F, 0x17, 0x2A));
    theme.set_scrollbar_thumb_hover(slint::Color::from_argb_u8(0x00, 0x0F, 0x17, 0x2A));
    theme.set_panel_radius(if glass { 16.0 } else { 12.0 });
    theme.set_row_radius(8.0);
}

fn apply_named_theme(theme: &Theme<'_>, name: &str) {
    match name {
        "light" => apply_preview_light_theme(theme, true),
        "emerald" => {
            theme.set_is_light(false);
            theme.set_liquid_glass(true);
            theme.set_accent(slint::Color::from_argb_u8(0xFF, 0x34, 0xD3, 0x99));
            theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0x6E, 0xE7, 0xB7));
            theme.set_pill_active_bg(slint::Color::from_argb_u8(0x38, 0x34, 0xD3, 0x99));
            theme.set_pill_active_border(slint::Color::from_argb_u8(0xFF, 0x34, 0xD3, 0x99));
            theme.set_panel_bg(slint::Color::from_argb_u8(0xD8, 0x0E, 0x1F, 0x1B));
            theme.set_panel_bg_bottom(slint::Color::from_argb_u8(0xE6, 0x08, 0x14, 0x12));
            theme.set_panel_border(slint::Color::from_argb_u8(0x48, 0x34, 0xD3, 0x99));
            theme.set_card_bg(slint::Color::from_argb_u8(0x16, 0xFF, 0xFF, 0xFF));
            theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0xEC, 0xFD, 0xF5));
            theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0x9C, 0xC7, 0xB8));
            theme.set_panel_radius(22.0);
        }
        "amber" => {
            theme.set_is_light(false);
            theme.set_liquid_glass(true);
            theme.set_accent(slint::Color::from_argb_u8(0xFF, 0xF5, 0x9E, 0x0B));
            theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0xFC, 0xD3, 0x4D));
            theme.set_pill_active_bg(slint::Color::from_argb_u8(0x38, 0xF5, 0x9E, 0x0B));
            theme.set_pill_active_border(slint::Color::from_argb_u8(0xFF, 0xF5, 0x9E, 0x0B));
            theme.set_panel_bg(slint::Color::from_argb_u8(0xDC, 0x1C, 0x18, 0x14));
            theme.set_panel_bg_bottom(slint::Color::from_argb_u8(0xE8, 0x12, 0x0F, 0x0C));
            theme.set_panel_border(slint::Color::from_argb_u8(0x42, 0xF5, 0x9E, 0x0B));
            theme.set_card_bg(slint::Color::from_argb_u8(0x15, 0xFF, 0xFF, 0xFF));
            theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0xFE, 0xF3, 0xC7));
            theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0xC9, 0xB7, 0x9C));
            theme.set_panel_radius(20.0);
        }
        "matcha" => {
            apply_preview_light_theme(theme, true);
            theme.set_accent(slint::Color::from_argb_u8(0xFF, 0x4D, 0x7C, 0x0F));
            theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0x3F, 0x62, 0x12));
            theme.set_pill_active_bg(slint::Color::from_argb_u8(0x2E, 0x65, 0xA3, 0x0D));
            theme.set_pill_active_border(slint::Color::from_argb_u8(0xFF, 0x4D, 0x7C, 0x0F));
            theme.set_panel_bg(slint::Color::from_argb_u8(0xE0, 0xF7, 0xF7, 0xEF));
            theme.set_panel_bg_bottom(slint::Color::from_argb_u8(0xEA, 0xEB, 0xF0, 0xDF));
            theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0x1F, 0x29, 0x18));
            theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0x55, 0x64, 0x48));
            theme.set_panel_radius(22.0);
        }
        "tokyo" => {
            theme.set_is_light(false);
            theme.set_liquid_glass(true);
            theme.set_accent(slint::Color::from_argb_u8(0xFF, 0xC0, 0x84, 0xFC));
            theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0xE8, 0x79, 0xF9));
            theme.set_pill_active_bg(slint::Color::from_argb_u8(0x38, 0xC0, 0x84, 0xFC));
            theme.set_pill_active_border(slint::Color::from_argb_u8(0xFF, 0xC0, 0x84, 0xFC));
            theme.set_panel_bg(slint::Color::from_argb_u8(0xDA, 0x16, 0x13, 0x2A));
            theme.set_panel_bg_bottom(slint::Color::from_argb_u8(0xE8, 0x0D, 0x0B, 0x1C));
            theme.set_panel_border(slint::Color::from_argb_u8(0x48, 0xE8, 0x79, 0xF9));
            theme.set_card_bg(slint::Color::from_argb_u8(0x18, 0xFF, 0xFF, 0xFF));
            theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0xF5, 0xF3, 0xFF));
            theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0xB4, 0xA9, 0xD6));
            theme.set_panel_radius(22.0);
        }
        _ => {}
    }
}

fn render_settings(out: PathBuf, tab: i32, subpage: Option<String>, section: i32, light: bool) {
    let width = 780u32;
    let height = 576u32;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PreviewPlatform(window.clone()))).unwrap();

    let ui = PipitSettings::new().unwrap();
    if light {
        apply_preview_light_theme(&ui.global::<Theme>(), true);
        ui.set_color_mode("light".into());
    }
    window.set_size(PhysicalSize::new(width, height));
    ui.set_active_tab(tab);
    if tab == 0 {
        ui.set_general_section(section);
    } else if tab == 2 {
        ui.set_search_section(section);
    }
    if let Some(sub) = subpage
        && tab == 3
    {
        if sub.contains('.') {
            ui.set_selected_plugin_id(sub.into());
        } else {
            ui.set_selected_extension(sub.into());
        }
    }
    ui.set_search_history_enabled(true);
    ui.set_search_history_count(12);
    ui.set_builtin_extensions_count(6);
    ui.set_functional_plugins_count(1);
    ui.set_feedback_text(SharedString::from("已保存并生效"));
    ui.set_current_hotkey(SharedString::from("Alt+Space"));
    ui.set_themes(ModelRc::new(VecModel::from(vec![
        SettingsThemeRow {
            id: "builtin.default".into(),
            name: "Pipit 默认".into(),
            description: "克制的深空灰 / 净白系统默认配色".into(),
            source: "内置".into(),
            accent: slint::Color::from_rgb_u8(0x4C, 0x8D, 0xFF),
            preview_bg: slint::Color::from_rgb_u8(0x1B, 0x1B, 0x1F),
            is_light: false,
            active: !light,
            icon_kind: "theme".into(),
            icon_text: "主".into(),
        },
        SettingsThemeRow {
            id: "builtin.liquid-ice".into(),
            name: "液态冰蓝".into(),
            description: "iOS 26 风格冷透玻璃质感，高光青蓝强调色".into(),
            source: "内置".into(),
            accent: slint::Color::from_rgb_u8(0x4F, 0xC3, 0xF7),
            preview_bg: slint::Color::from_rgb_u8(0x13, 0x20, 0x2E),
            is_light: false,
            active: false,
            icon_kind: "theme-ice".into(),
            icon_text: "冰".into(),
        },
        SettingsThemeRow {
            id: "com.pipit.theme.rose-glass".into(),
            name: "晨雾玫瑰 Rose Glass".into(),
            description: "柔和浅色液态玻璃主题，清透玫瑰粉强调色".into(),
            source: "插件".into(),
            accent: slint::Color::from_rgb_u8(0xE1, 0x1D, 0x48),
            preview_bg: slint::Color::from_rgb_u8(0xFF, 0xF5, 0xF7),
            is_light: true,
            active: light,
            icon_kind: "theme-rose".into(),
            icon_text: "玫".into(),
        },
    ])));
    ui.set_installed_plugins(ModelRc::new(VecModel::from(vec![
        SettingsInstalledPluginRow {
            id: "com.pipit.example.devtools".into(),
            name: "Rust 开发速查".into(),
            version: "1.0.0".into(),
            author: "Pipit Example".into(),
            description: "Rust 标准库文档、Crates.io 搜索与常用 Cargo 校验命令".into(),
            kind: "command".into(),
            kind_label: "命令插件".into(),
            runtime: "declarative".into(),
            host_api: "^1".into(),
            permissions_summary: "open".into(),
            commands_summary: "rs · Rust 标准库文档\ncr · Crates.io 搜索\n复制 Cargo 校验命令"
                .into(),
            scopes_summary: "".into(),
            pages_summary: "".into(),
            has_theme: false,
            enabled: true,
            bundled: true,
            bundled_optional: false,
            icon_kind: "code".into(),
            icon_text: "R".into(),
            accent: 4,
            icon: slint::Image::default(),
            has_icon: false,
        },
        SettingsInstalledPluginRow {
            id: "com.pipit.theme.nord-frost".into(),
            name: "北欧冰霜 Nord Frost".into(),
            version: "1.0.0".into(),
            author: "Pipit Example".into(),
            description: "北欧冷青蓝深色主题，搭配 iOS 26 液态玻璃折射描边".into(),
            kind: "theme".into(),
            kind_label: "主题插件".into(),
            runtime: "declarative".into(),
            host_api: "^1".into(),
            permissions_summary: "无额外权限".into(),
            commands_summary: "".into(),
            scopes_summary: "".into(),
            pages_summary: "".into(),
            has_theme: true,
            enabled: true,
            bundled: false,
            bundled_optional: false,
            icon_kind: "theme-nord".into(),
            icon_text: "北".into(),
            accent: 1,
            icon: slint::Image::default(),
            has_icon: false,
        },
    ])));
    ui.set_plugin_settings(ModelRc::new(VecModel::from(vec![
        SettingsPluginSettingRow {
            plugin_id: "com.pipit.example.devtools".into(),
            key: "channel".into(),
            label: "默认文档版本".into(),
            description: "控制 Rust 文档链接使用的通道".into(),
            setting_type: "select".into(),
            value: "stable".into(),
            options: ModelRc::new(VecModel::from(vec![
                "stable".into(),
                "beta".into(),
                "nightly".into(),
            ])),
            placeholder: "".into(),
            secret: false,
            has_secret: false,
        },
    ])));
    ui.set_perf_private_ws("9.4 MB".into());
    ui.set_perf_private_ok(true);
    ui.set_perf_tree_ws("34.8 MB".into());
    ui.set_perf_tree_ok(true);
    ui.set_perf_query_p95("1.42 ms".into());
    ui.set_perf_query_ok(true);
    ui.set_perf_cpu("0.0%".into());
    ui.set_perf_handles("284".into());
    ui.set_perf_uptime("12m 34s".into());
    ui.set_perf_query_detail(
        "最近 0.88 ms · 平均 1.05 ms · 共 42 次 · 工作集 34.8 MB / 提交 18.2 MB".into(),
    );
    ui.set_perf_inventory(
        "应用 118 · 文件 1420 · 文件夹 236 · 命令 38 · 插件命令 3 · 剪贴板 4".into(),
    );
    ui.set_plugins(ModelRc::new(VecModel::from(vec![
        SettingsPluginRow {
            id: "builtin.apps".into(),
            name: "应用搜索".into(),
            description: "搜索并启动已安装应用与常用内置工具".into(),
            runtime: "内置原生".into(),
            keywords: "应用名 · 拼音首字母".into(),
            enabled: true,
            icon_kind: "app".into(),
            icon_text: "应".into(),
            accent: 0,
        },
        SettingsPluginRow {
            id: "builtin.files".into(),
            name: "文件搜索".into(),
            description: "搜索常用目录与自定义项目目录中的文件".into(),
            runtime: "内置原生".into(),
            keywords: "文件名 · 扩展名".into(),
            enabled: true,
            icon_kind: "file".into(),
            icon_text: "文".into(),
            accent: 1,
        },
        SettingsPluginRow {
            id: "builtin.clipboard".into(),
            name: "剪贴板历史".into(),
            description: "默认关闭；事件驱动记录文本并忽略敏感格式".into(),
            runtime: "原生监听".into(),
            keywords: "clip · 剪贴板".into(),
            enabled: false,
            icon_kind: "clipboard".into(),
            icon_text: "剪".into(),
            accent: 4,
        },
    ])));
    ui.set_folders(ModelRc::new(VecModel::from(vec![SettingsFolderRow {
        path: "D:\\code\\pipit".into(),
    }])));
    ui.set_hide_empty_tabs(true);
    ui.set_scope_tabs_min_results(10);
    ui.set_source_hints(true);
    ui.set_scopes(ModelRc::new(VecModel::from(vec![
        SettingsScopeRow {
            id: "apps".into(),
            label: "应用".into(),
            source_label: "内置".into(),
            keywords: "app / yy / 应用".into(),
            icon_kind: "app".into(),
            icon_accent: 0,
            pinned: true,
            hotkey: "".into(),
        },
        SettingsScopeRow {
            id: "files".into(),
            label: "文件".into(),
            source_label: "内置".into(),
            keywords: "file / wj / 文件 / 文件夹 / 内容".into(),
            icon_kind: "file".into(),
            icon_accent: 2,
            pinned: true,
            hotkey: "Alt+F".into(),
        },
        SettingsScopeRow {
            id: "tools".into(),
            label: "开发者工具".into(),
            source_label: "内置".into(),
            keywords: "tool / dev / gj / 工具".into(),
            icon_kind: "convert".into(),
            icon_accent: 5,
            pinned: true,
            hotkey: "".into(),
        },
        SettingsScopeRow {
            id: "system".into(),
            label: "系统工具".into(),
            source_label: "内置".into(),
            keywords: "sys / xt / 窗口 / 进程 / 设置".into(),
            icon_kind: "system".into(),
            icon_accent: 1,
            pinned: true,
            hotkey: "".into(),
        },
    ])));
    ui.set_quicklinks(ModelRc::new(VecModel::from(vec![SettingsQuickLinkRow {
        keyword: "gh".into(),
        title: "GitHub".into(),
        url_template: "https://github.com/search?q={query}".into(),
    }])));
    ui.show().unwrap();

    render_to_png(&window, width, height, &out);
}

fn render_search_field_previews(out_dir: &Path) {
    std::fs::create_dir_all(out_dir).unwrap();
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PreviewPlatform(window.clone()))).unwrap();

    let ui = LauncherUi::new().unwrap();
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    ui.set_query_text(SharedString::from("pipit"));
    ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
        SearchScopeChip {
            key: "all".into(),
            label: "全部".into(),
            count: 20,
            active: true,
            empty: false,
        },
        SearchScopeChip {
            key: "apps".into(),
            label: "应用".into(),
            count: 1,
            active: false,
            empty: false,
        },
        SearchScopeChip {
            key: "files".into(),
            label: "文件".into(),
            count: 15,
            active: false,
            empty: false,
        },
        SearchScopeChip {
            key: "system".into(),
            label: "系统工具".into(),
            count: 2,
            active: false,
            empty: false,
        },
        SearchScopeChip {
            key: "web".into(),
            label: "网页".into(),
            count: 2,
            active: false,
            empty: false,
        },
    ])));
    let rows = sample_rows(6);
    ui.set_rows(ModelRc::new(VecModel::from(rows.clone())));
    ui.set_has_selection(true);
    ui.set_selected_index(6);
    if let Some(selected) = rows.get(6) {
        ui.set_selected_title(selected.title.clone());
        ui.set_selected_subtitle(selected.subtitle.clone());
        ui.set_selected_description(selected.description.clone());
        ui.set_selected_group(selected.group.clone());
        ui.set_selected_icon_text(selected.icon_text.clone());
        ui.set_selected_has_icon(false);
        ui.set_selected_accent(selected.accent);
        ui.set_selected_shortcut(selected.shortcut.clone());
    }
    ui.set_status_text(SharedString::from("Ready · 9 results"));
    ui.show().unwrap();

    let states = [("idle", 3, false), ("hover", 3, true), ("focus", 0, true)];
    for (theme_name, light) in [("dark", false), ("light", true)] {
        if light {
            apply_preview_light_theme(&ui.global::<Theme>(), true);
        }
        for (state, nav_zone, hovered) in states {
            ui.set_nav_zone(nav_zone);
            if hovered {
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(360.0, 28.0),
                    });
            } else {
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerExited);
            }
            let out = out_dir.join(format!("{theme_name}-{state}.png"));
            render_to_png(&window, WIDTH, HEIGHT, &out);
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "preview.png".into()));
    if out == Path::new("search-field") {
        let out_dir = args
            .next()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("artifacts/issue6-search-field"));
        render_search_field_previews(&out_dir);
        return;
    }
    let query = args.next().unwrap_or_default();
    if query == "settings" {
        let tab = args
            .next()
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(0);
        let mut subpage = None;
        let mut section = 0;
        let mut light = false;
        for arg in args {
            if arg == "light" {
                light = true;
            } else if let Some(value) = arg.strip_prefix("section=") {
                section = value.parse::<i32>().unwrap_or(0);
            } else {
                subpage = Some(arg);
            }
        }
        render_settings(out, tab, subpage, section, light);
        return;
    }
    let theme_arg = args.next().unwrap_or_default();
    let extra_arg = args.next();
    let scope_demo = theme_arg == "scope-demo" || extra_arg.as_deref() == Some("scope-demo");
    let nav_zone = extra_arg
        .as_deref()
        .and_then(|value| value.parse::<i32>().ok())
        .or_else(|| args.next().and_then(|value| value.parse::<i32>().ok()))
        .unwrap_or(0);
    let tool_demo = query == "tool-demo" || query == "tool-demo-arg";
    let clipboard_tab_demo = matches!(
        query.as_str(),
        "clipboard-tab" | "clipboard-tab-empty" | "clipboard-tab-preview"
    );
    let page_demo = matches!(
        query.as_str(),
        "page-json"
            | "page-diff"
            | "page-clipboard"
            | "page-clipboard-preview"
            | "page-clipboard-empty"
            | "page-windows"
            | "page-dynamic-detail"
    );
    let preview_height = if page_demo { 640 } else { HEIGHT };
    let empty = false;
    let actions_open = false;

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PreviewPlatform(window.clone()))).unwrap();

    let ui = LauncherUi::new().unwrap();
    if !theme_arg.is_empty() && theme_arg != "scope-demo" {
        apply_named_theme(&ui.global::<Theme>(), &theme_arg);
    }
    window.set_size(PhysicalSize::new(WIDTH, preview_height));
    if tool_demo {
        ui.set_active_tool_prefix("base64 ".into());
        ui.set_active_tool_label("base64".into());
        ui.set_query_text(if query == "tool-demo-arg" {
            "aGVsbG8=".into()
        } else {
            SharedString::default()
        });
    } else {
        ui.set_query_text(SharedString::from(query.as_str()));
    }
    if scope_demo {
        ui.set_active_scope_label("文件 › 名称".into());
        ui.set_search_placeholder("按文件或文件夹名称搜索……".into());
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "files:folders".into(),
                label: "文件夹".into(),
                count: 3,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "files:names".into(),
                label: "名称".into(),
                count: 5,
                active: true,
                empty: false,
            },
            SearchScopeChip {
                key: "files:content".into(),
                label: "内容".into(),
                count: 7,
                active: false,
                empty: false,
            },
        ])));
    }
    if page_demo {
        apply_page_preview(&ui, &query);
    }
    if !query.is_empty() && !tool_demo {
        let active_key = if scope_demo { "files" } else { "all" };
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "all".into(),
                label: "全部".into(),
                count: 20,
                active: active_key == "all",
                empty: false,
            },
            SearchScopeChip {
                key: "apps".into(),
                label: "应用".into(),
                count: 1,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "files".into(),
                label: "文件".into(),
                count: 15,
                active: active_key == "files",
                empty: false,
            },
            SearchScopeChip {
                key: "system".into(),
                label: "系统工具".into(),
                count: 2,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "web".into(),
                label: "网页".into(),
                count: 2,
                active: false,
                empty: false,
            },
        ])));
    }
    if clipboard_tab_demo {
        ui.set_query_text(SharedString::default());
        ui.set_active_scope_id("clipboard".into());
        ui.set_active_scope_label("剪贴板".into());
        ui.set_search_placeholder("筛选剪贴板内容…".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "all".into(),
                label: "全部".into(),
                count: 20,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "apps".into(),
                label: "应用".into(),
                count: 2,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "files".into(),
                label: "文件".into(),
                count: 15,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "clipboard".into(),
                label: "剪贴板".into(),
                count: 5,
                active: true,
                empty: false,
            },
            SearchScopeChip {
                key: "web".into(),
                label: "网页".into(),
                count: 2,
                active: false,
                empty: false,
            },
        ])));
        let tab_rows = if query == "clipboard-tab-empty" {
            Vec::new()
        } else {
            vec![
                page_row(
                    13,
                    "git status && cargo test --workspace",
                    "35 字符 · 1 行",
                    "clipboard",
                    true,
                    true,
                ),
                page_row(
                    12,
                    "第一行 ⏎ 第二行短文本直接展示",
                    "17 字符 · 2 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    11,
                    "Pipit 剪贴板长文本只显示首行摘要并在点击时弹出窗口预览…",
                    "长文本 · 268 字符 · 6 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    10,
                    "https://github.com/openai/codex",
                    "31 字符 · 1 行",
                    "clipboard",
                    false,
                    false,
                ),
                page_row(
                    9,
                    "图片 1280 × 720",
                    "图片 · 28.0 KB",
                    "clipboard",
                    false,
                    false,
                ),
            ]
        };
        ui.set_clipboard_tab_rows(ModelRc::new(VecModel::from(tab_rows)));
        ui.set_clipboard_tab_selected_row(0);
        ui.set_clipboard_tab_persist_enabled(query == "clipboard-tab-preview");
        ui.set_clipboard_tab_summary(
            if query == "clipboard-tab-preview" {
                "4 条文本 · 1 张图片 · 已开启持久保存"
            } else {
                "4 条文本 · 1 张图片 · 仅内存 · 退出清空"
            }
            .into(),
        );
        ui.set_clipboard_tab_has_history(query != "clipboard-tab-empty");
        ui.set_clipboard_tab_actions(ModelRc::new(VecModel::from(
            if query == "clipboard-tab-empty" {
                Vec::new()
            } else {
                vec![
                    page_action("unpin_all", "取消全部固定", false, false, true),
                    page_action("clear", "清空历史", false, true, true),
                ]
            },
        )));
        if query == "clipboard-tab-preview" {
            ui.set_clipboard_tab_blocks(ModelRc::new(VecModel::from(vec![
                PageBlock {
                    kind: "key_value".into(),
                    label: "摘要".into(),
                    title: String::new().into(),
                    text: "268 字符 · 6 行 · 已固定".into(),
                    tone: String::new().into(),
                    copyable: false,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
                PageBlock {
                    kind: "paragraph".into(),
                    label: "全文预览".into(),
                    title: String::new().into(),
                    text: "Pipit 剪贴板长文本只显示首行摘要并在点击时弹出窗口预览。\n\n这里展示更长的正文内容，保留换行并支持滚动查看。\n第三行：预览弹窗只在需要时出现，列表保持单列简洁。\n第四行：复制并关闭会直接写回系统剪贴板。\n第五行：按 Esc 可关闭预览回到列表。\n第六行：短文本不会弹出此窗口。".into(),
                    tone: String::new().into(),
                    copyable: true,
                    items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
                },
            ])));
            ui.set_clipboard_tab_preview_open(true);
        } else {
            ui.set_clipboard_tab_preview_open(false);
        }
    }
    let rows = if empty { Vec::new() } else { sample_rows(0) };
    ui.set_rows(ModelRc::new(VecModel::from(rows.clone())));
    ui.set_has_selection(!empty);
    ui.set_selected_index(0);
    if let Some(selected) = rows.first() {
        ui.set_selected_title(selected.title.clone());
        ui.set_selected_subtitle(selected.subtitle.clone());
        ui.set_selected_description(selected.description.clone());
        ui.set_selected_group(selected.group.clone());
        ui.set_selected_icon_text(selected.icon_text.clone());
        ui.set_selected_has_icon(false);
        ui.set_selected_accent(selected.accent);
        ui.set_selected_shortcut(selected.shortcut.clone());
    }
    ui.set_status_text(SharedString::from("Ready · 9 results"));
    if actions_open && !rows.is_empty() {
        let action_data = [
            ("打开", "Code.exe", "开", 0),
            ("在资源管理器中显示", "选中该文件或文件夹", "显", 1),
            (
                "复制路径",
                "C:\\Program Files\\Microsoft VS Code\\Code.exe",
                "路",
                2,
            ),
            ("复制名称", "Visual Studio Code", "名", 3),
        ];
        let actions = action_data
            .iter()
            .enumerate()
            .map(|(index, (title, subtitle, glyph, accent))| LauncherAction {
                title: SharedString::from(*title),
                subtitle: SharedString::from(*subtitle),
                icon_text: SharedString::from(*glyph),
                icon_kind: SharedString::from("app"),
                accent: *accent,
                selected: index == 0,
            })
            .collect::<Vec<_>>();
        ui.set_actions(ModelRc::new(VecModel::from(actions)));
        ui.set_actions_open(true);
        ui.set_selected_action(0);
    }
    if !actions_open {
        ui.set_actions_open(false);
    }
    ui.show().unwrap();
    ui.set_nav_zone(nav_zone);

    render_to_png(&window, WIDTH, preview_height, &out);
}
