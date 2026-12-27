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

    // Retired host built-ins follow the bundled plugin's installation and
    // enable state; an absent plugin is disabled, not re-enabled by legacy
    // settings flags.
    let developer_tools_enabled = installed
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
        .is_some_and(|plugin| plugin.enabled);
    let system_tools_enabled = installed
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.system-tools")
        .is_some_and(|plugin| plugin.enabled);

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
        for retired in ["builtin.json", "builtin.diff", "builtin.settings"] {
            assert!(
                items.iter().all(|item| item.id != retired),
                "retired built-in must not appear without its bundled plugin: {retired}"
            );
        }
        let win = items.iter().find(|i| i.id == "builtin.windows").unwrap();
        assert!(win.enabled);
        let plugin_item = items
            .iter()
            .find(|i| i.id == "plugin:com.test.traydemo:quick")
            .unwrap();
        assert_eq!(plugin_item.source, "插件");
        assert!(plugin_item.enabled);

        let manifest = |id: &str| {
            parse_package(&format!(
                "PIPIT-PLUGIN-V3\n[plugin]\nid = {id}\nname = {id}\nversion = 1.0.0\n[scope.find]\nlabel = Find\n"
            ))
            .unwrap()
        };
        let with_plugins = vec![
            InstalledPlugin {
                package: manifest("com.pipit.developer-tools"),
                enabled: true,
                bundled: true,
                bundled_policy: None,
            },
            InstalledPlugin {
                package: manifest("com.pipit.system-tools"),
                enabled: false,
                bundled: true,
                bundled_policy: None,
            },
        ];
        let items = build_tray_quick_items(&settings, &with_plugins);
        let json = items.iter().find(|i| i.id == "builtin.json").unwrap();
        assert!(!json.enabled, "tray override still applies");
        let diff = items.iter().find(|i| i.id == "builtin.diff").unwrap();
        assert!(diff.enabled);
        assert!(
            items.iter().all(|item| item.id != "builtin.settings"),
            "disabled system-tools plugin hides the retired settings entry"
        );
    }
}
