//! Renders the launcher UI off-screen to a PNG so the visual design can be
//! reviewed without an interactive desktop session.
//!
//! Usage: cargo run -p pipit-ui --example render_preview -- <out.png> [query]

use std::path::PathBuf;
use std::rc::Rc;

use pipit_ui::{
    LauncherAction, LauncherRow, LauncherUi, PerfPluginRow, PipitSettings, SearchScopeChip,
    SettingsFolderRow, SettingsInstalledPluginRow, SettingsPluginRow, SettingsPluginSettingRow,
    SettingsQuickLinkRow, SettingsScopeRow, SettingsThemeRow, Theme,
};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, SharedString, VecModel};

const WIDTH: u32 = 720;
const HEIGHT: u32 = 490;

struct PreviewPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for PreviewPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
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

fn apply_preview_light_theme(theme: &Theme<'_>, glass: bool) {
    theme.set_is_light(true);
    theme.set_liquid_glass(glass);
    theme.set_panel_bg(slint::Color::from_argb_u8(
        if glass { 0xDC } else { 0xFA },
        0xF8,
        0xFA,
        0xFC,
    ));
    theme.set_panel_bg_bottom(slint::Color::from_argb_u8(
        if glass { 0xE6 } else { 0xFA },
        0xED,
        0xF1,
        0xF7,
    ));
    theme.set_sidebar_bg(slint::Color::from_argb_u8(
        if glass { 0xB8 } else { 0xF5 },
        0xF1,
        0xF4,
        0xF9,
    ));
    theme.set_header_bg(slint::Color::from_argb_u8(0x99, 0xFF, 0xFF, 0xFF));
    theme.set_footer_bg(slint::Color::from_argb_u8(0xAA, 0xEE, 0xF1, 0xF6));
    theme.set_card_bg(slint::Color::from_argb_u8(0xB8, 0xFF, 0xFF, 0xFF));
    theme.set_card_hover(slint::Color::from_argb_u8(0xDC, 0xFF, 0xFF, 0xFF));
    theme.set_card_border(slint::Color::from_argb_u8(0x22, 0x0F, 0x17, 0x2A));
    theme.set_input_bg(slint::Color::from_argb_u8(0xCC, 0xFF, 0xFF, 0xFF));
    theme.set_input_border(slint::Color::from_argb_u8(0x28, 0x0F, 0x17, 0x2A));
    theme.set_row_selected(slint::Color::from_argb_u8(0x1F, 0x0F, 0x17, 0x2A));
    theme.set_row_hover(slint::Color::from_argb_u8(0x0E, 0x0F, 0x17, 0x2A));
    theme.set_pill_bg(slint::Color::from_argb_u8(0x99, 0xFF, 0xFF, 0xFF));
    theme.set_pill_active_bg(slint::Color::from_argb_u8(0x24, 0x25, 0x63, 0xEB));
    theme.set_pill_active_border(slint::Color::from_argb_u8(0xFF, 0x3B, 0x82, 0xF6));
    theme.set_panel_border(slint::Color::from_argb_u8(0xB0, 0xFF, 0xFF, 0xFF));
    theme.set_divider(slint::Color::from_argb_u8(0x14, 0x0F, 0x17, 0x2A));
    theme.set_glass_rim_top(slint::Color::from_argb_u8(0xD8, 0xFF, 0xFF, 0xFF));
    theme.set_glass_rim_bottom(slint::Color::from_argb_u8(0x2A, 0x0F, 0x17, 0x2A));
    theme.set_glass_sheen(slint::Color::from_argb_u8(0x52, 0xFF, 0xFF, 0xFF));
    theme.set_shadow_color(slint::Color::from_argb_u8(0x44, 0x0F, 0x17, 0x2A));
    theme.set_text_primary(slint::Color::from_argb_u8(0xFF, 0x14, 0x18, 0x21));
    theme.set_text_secondary(slint::Color::from_argb_u8(0xFF, 0x47, 0x55, 0x69));
    theme.set_text_muted(slint::Color::from_argb_u8(0xFF, 0x64, 0x74, 0x8B));
    theme.set_accent(slint::Color::from_argb_u8(0xFF, 0x25, 0x63, 0xEB));
    theme.set_accent_text(slint::Color::from_argb_u8(0xFF, 0x1D, 0x4E, 0xD8));
    theme.set_success_text(slint::Color::from_argb_u8(0xFF, 0x04, 0x78, 0x57));
    theme.set_scrollbar_thumb(slint::Color::from_argb_u8(0x30, 0x0F, 0x17, 0x2A));
    theme.set_scrollbar_thumb_hover(slint::Color::from_argb_u8(0x5A, 0x0F, 0x17, 0x2A));
    theme.set_panel_radius(if glass { 20.0 } else { 13.0 });
    theme.set_row_radius(if glass { 11.0 } else { 8.0 });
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

fn render_settings(out: PathBuf, tab: i32, subpage: Option<String>, light: bool) {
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
    if let Some(sub) = subpage {
        if tab == 3 {
            ui.set_selected_extension(sub.into());
        } else if tab == 4 {
            ui.set_selected_plugin_id(sub.into());
        }
    }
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
            commands_summary: "rs · Rust 标准库文档\ncr · Crates.io 搜索\n复制 Cargo 校验命令"
                .into(),
            has_theme: false,
            enabled: true,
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
            commands_summary: "".into(),
            has_theme: true,
            enabled: true,
        },
    ])));
    ui.set_plugin_settings(ModelRc::new(VecModel::from(vec![
        SettingsPluginSettingRow {
            plugin_id: "com.pipit.example.devtools".into(),
            key: "channel".into(),
            label: "默认文档版本".into(),
            value: "stable".into(),
            secret: false,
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
    ui.set_perf_plugins(ModelRc::new(VecModel::from(vec![
        PerfPluginRow {
            id: "com.pipit.example.devtools".into(),
            name: "Rust 开发速查".into(),
            kind: "命令插件".into(),
            calls: 12,
            failures: 0,
            avg_ms_text: "0.42 ms".into(),
            total_ms_text: "5.04 ms".into(),
            last_ms_text: "0.31 ms".into(),
            status: "正常".into(),
            tripped: false,
        },
        PerfPluginRow {
            id: "com.pipit.theme.nord-frost".into(),
            name: "北欧冰霜 Nord Frost".into(),
            kind: "主题插件".into(),
            calls: 0,
            failures: 0,
            avg_ms_text: "0.00 ms".into(),
            total_ms_text: "0.0 ms".into(),
            last_ms_text: "0.00 ms".into(),
            status: "正常".into(),
            tripped: false,
        },
    ])));
    ui.set_plugins(ModelRc::new(VecModel::from(vec![
        SettingsPluginRow {
            id: "builtin.apps".into(),
            name: "应用搜索".into(),
            description: "搜索并启动已安装应用与常用内置工具".into(),
            runtime: "内置原生".into(),
            keywords: "应用名 · 拼音首字母".into(),
            enabled: true,
        },
        SettingsPluginRow {
            id: "builtin.files".into(),
            name: "文件搜索".into(),
            description: "搜索常用目录与自定义项目目录中的文件".into(),
            runtime: "内置原生".into(),
            keywords: "文件名 · 扩展名".into(),
            enabled: true,
        },
        SettingsPluginRow {
            id: "builtin.clipboard".into(),
            name: "剪贴板历史".into(),
            description: "默认关闭；事件驱动记录文本并忽略敏感格式".into(),
            runtime: "原生监听".into(),
            keywords: "clip · 剪贴板".into(),
            enabled: false,
        },
    ])));
    ui.set_folders(ModelRc::new(VecModel::from(vec![SettingsFolderRow {
        path: "D:\\code\\pipit".into(),
    }])));
    ui.set_scopes(ModelRc::new(VecModel::from(vec![
        SettingsScopeRow {
            id: "all".into(),
            label: "全部".into(),
            source_label: "核心".into(),
            keywords: "".into(),
            pinned: true,
            hotkey: "".into(),
        },
        SettingsScopeRow {
            id: "files".into(),
            label: "文件".into(),
            source_label: "核心".into(),
            keywords: "file / wj / 文件".into(),
            pinned: true,
            hotkey: "Alt+F".into(),
        },
        SettingsScopeRow {
            id: "content".into(),
            label: "文件内容".into(),
            source_label: "核心".into(),
            keywords: "in / find / nr / 内容".into(),
            pinned: true,
            hotkey: "Ctrl+Shift+F".into(),
        },
        SettingsScopeRow {
            id: "processes".into(),
            label: "进程".into(),
            source_label: "扩展".into(),
            keywords: "kill / proc / jc / 进程".into(),
            pinned: false,
            hotkey: "".into(),
        },
    ])));
    ui.set_quicklinks(ModelRc::new(VecModel::from(vec![SettingsQuickLinkRow {
        keyword: "gh".into(),
        title: "GitHub".into(),
        url_template: "https://github.com/search?q={query}".into(),
    }])));
    ui.show().unwrap();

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
    image.save(&out).unwrap();
    println!("wrote {} ({}x{})", out.display(), width, height);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "preview.png".into()));
    let query = args.next().unwrap_or_default();
    if query == "settings" {
        let tab = args
            .next()
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(0);
        let next = args.next();
        let (subpage, light) = match next.as_deref() {
            Some("light") => (None, true),
            _ => (next, args.next().is_some_and(|v| v == "light")),
        };
        render_settings(out, tab, subpage, light);
        return;
    }
    let theme_arg = args.next().unwrap_or_default();
    let scope_demo = theme_arg == "scope-demo" || args.next().is_some_and(|v| v == "scope-demo");
    let tool_demo = query == "tool-demo" || query == "tool-demo-arg";
    let empty = false;
    let actions_open = false;

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PreviewPlatform(window.clone()))).unwrap();

    let ui = LauncherUi::new().unwrap();
    if !theme_arg.is_empty() && theme_arg != "scope-demo" {
        apply_named_theme(&ui.global::<Theme>(), &theme_arg);
    }
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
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
        ui.set_active_scope_label("OpenCode".into());
        ui.set_search_placeholder("搜索 OpenCode 会话…".into());
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "agent".into(),
                label: "全部 Agent 会话".into(),
                count: 14,
                active: false,
            },
            SearchScopeChip {
                key: "opencode".into(),
                label: "OpenCode".into(),
                count: 8,
                active: true,
            },
            SearchScopeChip {
                key: "codex".into(),
                label: "Codex".into(),
                count: 6,
                active: false,
            },
        ])));
    }
    if !query.is_empty() && !tool_demo {
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "all".into(),
                label: "全部".into(),
                count: 10,
                active: true,
            },
            SearchScopeChip {
                key: "apps".into(),
                label: "应用".into(),
                count: 5,
                active: false,
            },
            SearchScopeChip {
                key: "files".into(),
                label: "文件".into(),
                count: 2,
                active: false,
            },
            SearchScopeChip {
                key: "folders".into(),
                label: "文件夹".into(),
                count: 1,
                active: false,
            },
            SearchScopeChip {
                key: "content".into(),
                label: "内容".into(),
                count: 0,
                active: false,
            },
            SearchScopeChip {
                key: "commands".into(),
                label: "命令".into(),
                count: 1,
                active: false,
            },
            SearchScopeChip {
                key: "web".into(),
                label: "网页".into(),
                count: 1,
                active: false,
            },
        ])));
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

    let mut buffer = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
    let mut drawn = false;
    for _ in 0..4 {
        window.request_redraw();
        drawn |= window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, WIDTH as usize);
        });
    }
    assert!(drawn, "nothing was rendered");

    let mut image = image::RgbaImage::new(WIDTH, HEIGHT);
    for (pixel, src) in image.pixels_mut().zip(buffer.iter()) {
        *pixel = image::Rgba([src.red, src.green, src.blue, src.alpha]);
    }
    image.save(&out).unwrap();
    println!("wrote {} ({}x{})", out.display(), WIDTH, HEIGHT);
}
