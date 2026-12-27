//! Configurable system tray (Windows) / menu bar (macOS) quick-launch registry.
//!
//! Combines built-in quick actions with `[tray.<id>]` entries contributed by
//! enabled third-party plugins, applying user overrides from `settings.conf`.

use pipit_protocol::view::TrayQuickItem;

use crate::{plugin_packages::InstalledPlugin, settings::AppSettings};

pub fn build_tray_quick_items(
    settings: &AppSettings,
    installed: &[InstalledPlugin],
) -> Vec<TrayQuickItem> {
    let mut items = Vec::new();

    let developer_tools_enabled = installed
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
        .map_or(settings.plugins.transforms, |plugin| plugin.enabled);
    let system_tools_enabled = installed
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.system-tools")
        .map_or(settings.plugins.system_settings, |plugin| plugin.enabled);

    let builtins = [
        ("builtin.clipboard", "剪贴板历史", true, true),
        ("builtin.json", "JSON 工具", developer_tools_enabled, true),
        ("builtin.diff", "文本 Diff", developer_tools_enabled, true),
        (
            "builtin.windows",
            "窗口管理",
            settings.plugins.windows,
            false,
        ),
        (
            "builtin.settings",
            "系统设置搜索",
            system_tools_enabled,
            false,
        ),
    ];

    for (id, title, available, default_enabled) in builtins {
        if !available {
            continue;
        }
        let enabled = settings
            .tray_item_overrides
            .get(id)
            .copied()
            .unwrap_or(default_enabled);
        items.push(TrayQuickItem {
            id: id.to_owned(),
            title: title.to_owned(),
            source: "内置".to_owned(),
            enabled,
        });
    }

    for plugin in installed {
        if !plugin.enabled {
            continue;
        }
        for spec in &plugin.package.tray_items {
            let full_id = format!("plugin:{}:{}", plugin.package.id, spec.id);
            let enabled = settings
                .tray_item_overrides
                .get(&full_id)
                .copied()
                .unwrap_or(spec.default_enabled);
            items.push(TrayQuickItem {
                id: full_id,
                title: spec.title.clone(),
                source: "插件".to_owned(),
                enabled,
            });
        }
    }

    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_packages::parse_package;

    #[test]
    fn merges_builtin_plugin_items_and_overrides() {
        let mut settings = AppSettings::default();
        settings
            .tray_item_overrides
            .insert("builtin.json".into(), false);
        settings
            .tray_item_overrides
            .insert("builtin.windows".into(), true);

        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.traydemo
name = Tray Demo
version = 1.0.0
[command.a]
title = A
action = copy_text
value = hi
[tray.quick]
title = 插件快捷项
action = copy_text
value = hi
default_enabled = true
",
        )
        .unwrap();

        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }];
        let items = build_tray_quick_items(&settings, &installed);
        let json = items.iter().find(|i| i.id == "builtin.json").unwrap();
        assert!(!json.enabled);
        let win = items.iter().find(|i| i.id == "builtin.windows").unwrap();
        assert!(win.enabled);
        let plugin_item = items
            .iter()
            .find(|i| i.id == "plugin:com.test.traydemo:quick")
            .unwrap();
        assert_eq!(plugin_item.source, "插件");
        assert!(plugin_item.enabled);
    }
}
