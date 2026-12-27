//! Unit tests for `kernel::plugin_cli`.

use super::*;
use crate::cli::PluginSubcommand;

fn cli_temp_root(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let root =
        std::env::temp_dir().join(format!("pipit-cli-{label}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn cli_package_bytes(id: &str, version: &str) -> Vec<u8> {
    let manifest = format!(
        "PIPIT-PLUGIN-V3\n[plugin]\nid = {id}\nname = {id}\nversion = {version}\nauthor = Pipit\nruntime = declarative\n\n[command.run]\ntitle = Run\nkeywords = run\naction = copy_text\nvalue = ok\n"
    );
    crate::plugin_packages::create_stored_zip(&[("manifest.pipit", manifest.as_bytes())])
}

fn cli_write_package(
    dir: &std::path::Path,
    name: &str,
    id: &str,
    version: &str,
) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("{name}.pipitpkg"));
    std::fs::write(&path, cli_package_bytes(id, version)).unwrap();
    path
}

#[test]
fn plugin_cli_syncs_bundled_plugins_and_enforces_policies() {
    let root = cli_temp_root("bundled");
    let bundled = root.join("bundled");
    let installed = root.join("installed");
    let workers = root.join("workers");
    let data = root.join("data");
    let id = "com.pipit.agent-sessions";
    let bundled_path = cli_write_package(&bundled, id, id, "1.0.0");

    assert!(!plugin_subcommand_triggers_sync(
        &PluginSubcommand::Validate(bundled_path.clone())
    ));
    let pack_dir = root.join("pack-dir");
    std::fs::create_dir_all(&pack_dir).unwrap();
    assert!(!plugin_subcommand_triggers_sync(&PluginSubcommand::Pack {
        dir: pack_dir,
        out: None,
    }));
    assert!(!plugin_subcommand_triggers_sync(&PluginSubcommand::Init {
        dir: root.join("init-dir"),
        wasm: false,
    }));
    assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::List));
    assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Smoke {
        id: id.to_owned(),
        scope: "agent-sessions".to_owned(),
        query: String::new(),
        limit: 5,
    }));
    assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Enable(
        id.to_owned()
    )));
    assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Disable(
        id.to_owned()
    )));
    assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Install(
        bundled_path.clone()
    )));
    assert!(plugin_subcommand_triggers_sync(
        &PluginSubcommand::Uninstall(id.to_owned())
    ));

    run_plugin_cli_with_paths(
        PluginSubcommand::Validate(bundled_path),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    assert!(!installed.exists(), "validate must not trigger sync");
    run_plugin_cli_with_paths(
        PluginSubcommand::Init {
            dir: root.join("init-dir"),
            wasm: false,
        },
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    assert!(!installed.exists(), "init must not trigger sync");

    run_plugin_cli_with_paths(
        PluginSubcommand::List,
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    let installed_file = installed.join(format!("{id}.pipitpkg"));
    assert!(installed_file.exists());
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].enabled);
    assert!(loaded[0].bundled);
    let list_line = format_plugin_list_entry(&loaded[0]);
    assert!(list_line.ends_with("\tsource=bundled"));
    assert!(list_line.contains("\t1.0.0\tenabled\t"));

    run_plugin_cli_with_paths(
        PluginSubcommand::Disable(id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    let disabled = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert!(!disabled[0].enabled);
    assert!(disabled[0].bundled);
    run_plugin_cli_with_paths(
        PluginSubcommand::List,
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    assert!(
        !crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers
        )[0]
        .enabled
    );
    assert!(
        std::fs::read_to_string(installed.join("state.conf"))
            .unwrap()
            .contains("com.pipit.agent-sessions=disabled")
    );

    let worker_count = std::fs::read_dir(&workers)
        .map(|entries| entries.count())
        .unwrap_or(0);
    let error = run_plugin_cli_with_paths(
        PluginSubcommand::Uninstall(id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap_err();
    assert!(error.contains("不能卸载"));
    assert!(installed_file.exists());
    assert_eq!(
        std::fs::read_dir(&workers)
            .map(|entries| entries.count())
            .unwrap_or(0),
        worker_count
    );
    let error = run_plugin_cli_with_paths(
        PluginSubcommand::Smoke {
            id: id.to_owned(),
            scope: "agent-sessions".to_owned(),
            query: String::new(),
            limit: 5,
        },
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap_err();
    assert!(error.contains("enabled plugin"));
    run_plugin_cli_with_paths(
        PluginSubcommand::Enable(id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    assert!(
        crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers
        )[0]
        .enabled
    );
    run_plugin_cli_with_paths(
        PluginSubcommand::Disable(id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();

    let higher = cli_write_package(&root, "higher", id, "2.0.0");
    run_plugin_cli_with_paths(
        PluginSubcommand::Install(higher),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    let updated = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(updated[0].package.version, "2.0.0");
    assert!(
        !updated[0].bundled,
        "a same-id package installed from outside the bundled dir is a user package"
    );
    assert_eq!(updated[0].bundled_policy, None);
    assert!(
        !updated[0].enabled,
        "explicit same-id update keeps disabled state"
    );
    for (name, version) in [("low", "1.0.0"), ("equal", "2.0.0")] {
        let candidate = cli_write_package(&root, name, id, version);
        let error = run_plugin_cli_with_paths(
            PluginSubcommand::Install(candidate),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap_err();
        assert!(error.contains("拒绝安装随附插件"), "{error}");
        assert_eq!(
            crate::bundled_plugins::load_installed_with_bundled_dir(
                Some(&bundled),
                &installed,
                &workers
            )[0]
            .package
            .version,
            "2.0.0"
        );
    }

    let user_id = "com.example.user";
    let user_package = cli_write_package(&root, "user", user_id, "1.0.0");
    run_plugin_cli_with_paths(
        PluginSubcommand::Install(user_package.clone()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    run_plugin_cli_with_paths(
        PluginSubcommand::Disable(user_id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    run_plugin_cli_with_paths(
        PluginSubcommand::Install(user_package),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let user = loaded
        .iter()
        .find(|plugin| plugin.package.id == user_id)
        .expect("user plugin");
    assert!(!user.bundled);
    assert!(user.bundled_policy.is_none());
    assert!(!user.enabled, "reinstall preserves disabled state");
    assert!(
        format_plugin_list_entry(user).ends_with("\tbundled=none\tsource=user"),
        "user plugin list columns"
    );
    assert_eq!(
        format_plugin_list_entry(
            &crate::bundled_plugins::load_installed_with_bundled_dir(
                Some(&bundled),
                &installed,
                &workers
            )
            .into_iter()
            .find(|plugin| plugin.package.id == id)
            .expect("required plugin")
        ),
        format!(
            "{id}\t2.0.0\tdisabled\tcommand\tdeclarative\t1 commands\tbundled=none\tsource=user"
        )
    );
    assert!(
        std::fs::read_to_string(installed.join("state.conf"))
            .unwrap()
            .contains("com.pipit.agent-sessions=disabled")
    );
    run_plugin_cli_with_paths(
        PluginSubcommand::Uninstall(user_id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
    )
    .unwrap();
    assert!(!installed.join(format!("{user_id}.pipitpkg")).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn plugin_cli_optional_bundled_lifecycle_list_columns_and_restore() {
    let root = cli_temp_root("optional");
    let bundled = root.join("bundled");
    let installed = root.join("installed");
    let workers = root.join("workers");
    let data = root.join("data");
    let required_id = "com.pipit.agent-sessions";
    let optional_id = "com.pipit.translate";
    cli_write_package(&bundled, required_id, required_id, "1.0.0");
    let optional_bundled_path = cli_write_package(&bundled, optional_id, optional_id, "0.1.0");

    let run = |subcmd: PluginSubcommand| {
        run_plugin_cli_with_paths(subcmd, Some(&bundled), &installed, &workers, Some(&data))
    };

    run(PluginSubcommand::List).unwrap();
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(loaded.len(), 2);
    let required = loaded
        .iter()
        .find(|plugin| plugin.package.id == required_id)
        .unwrap();
    let optional = loaded
        .iter()
        .find(|plugin| plugin.package.id == optional_id)
        .unwrap();
    assert!(optional.enabled);
    assert!(optional.bundled);
    assert_eq!(
        format_plugin_list_entry(required),
        format!(
            "{required_id}\t1.0.0\tenabled\tcommand\tdeclarative\t1 commands\tbundled=required\tsource=bundled"
        )
    );
    assert_eq!(
        format_plugin_list_entry(optional),
        format!(
            "{optional_id}\t0.1.0\tenabled\tcommand\tdeclarative\t1 commands\tbundled=optional\tsource=bundled"
        )
    );

    run(PluginSubcommand::Disable(optional_id.to_owned())).unwrap();
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let optional = loaded
        .iter()
        .find(|plugin| plugin.package.id == optional_id)
        .unwrap();
    assert!(!optional.enabled);

    run(PluginSubcommand::Uninstall(optional_id.to_owned())).unwrap();
    assert!(!installed.join(format!("{optional_id}.pipitpkg")).exists());
    let state = std::fs::read_to_string(installed.join("state.conf")).unwrap();
    assert!(state.contains("com.pipit.translate=uninstalled"));
    assert!(!state.contains("com.pipit.translate=disabled"));

    // A later list runs sync again and must not reinstall the tombstoned package.
    run(PluginSubcommand::List).unwrap();
    assert!(!installed.join(format!("{optional_id}.pipitpkg")).exists());
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].package.id, required_id);
    assert!(
        std::fs::read_to_string(installed.join("state.conf"))
            .unwrap()
            .contains("com.pipit.translate=uninstalled")
    );

    let error = run(PluginSubcommand::Smoke {
        id: optional_id.to_owned(),
        scope: "translate".to_owned(),
        query: String::new(),
        limit: 5,
    })
    .unwrap_err();
    assert!(error.contains("enabled plugin"));
    assert!(error.contains("is not installed"));

    // Explicit install of the bundled optional package restores and enables it.
    run(PluginSubcommand::Install(optional_bundled_path.clone())).unwrap();
    assert!(installed.join(format!("{optional_id}.pipitpkg")).exists());
    let state = std::fs::read_to_string(installed.join("state.conf")).unwrap();
    assert!(!state.contains("=uninstalled"));
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let optional = loaded
        .iter()
        .find(|plugin| plugin.package.id == optional_id)
        .unwrap();
    assert!(optional.enabled);
    assert!(optional.bundled);
    assert!(format_plugin_list_entry(optional).ends_with("\tbundled=optional\tsource=bundled"));

    // Optional accepts same/lower versions; disabled is preserved unless tombstoned.
    run(PluginSubcommand::Install(optional_bundled_path.clone())).unwrap();
    run(PluginSubcommand::Disable(optional_id.to_owned())).unwrap();
    let lower = cli_write_package(&root, "lower-optional", optional_id, "0.0.9");
    run(PluginSubcommand::Install(lower)).unwrap();
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let optional = loaded
        .iter()
        .find(|plugin| plugin.package.id == optional_id)
        .unwrap();
    assert_eq!(optional.package.version, "0.0.9");
    assert!(
        !optional.enabled,
        "disabled optional plugin stays disabled across explicit install"
    );

    // Required uninstall remains rejected without touching files.
    let error = run(PluginSubcommand::Uninstall(required_id.to_owned())).unwrap_err();
    assert!(error.contains("不能卸载"));
    assert!(installed.join(format!("{required_id}.pipitpkg")).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn plugin_cli_runs_legacy_migration_so_enable_before_first_gui_is_not_clobbered() {
    let root = cli_temp_root("legacy-cli");
    let bundled = root.join("bundled");
    let installed = root.join("installed");
    let workers = root.join("workers");
    let data = root.join("data");
    let dev_id = "com.pipit.developer-tools";
    let sys_id = "com.pipit.system-tools";
    cli_write_package(&bundled, dev_id, dev_id, "0.2.0");
    cli_write_package(&bundled, sys_id, sys_id, "0.2.0");

    let mut settings = AppSettings::default();
    settings.plugins.transforms = false;

    // First launch is the CLI (no GUI startup ran migration yet): List syncs
    // packages and applies the one-time opt-out migration.
    run_plugin_cli_with_paths_and_settings(
        PluginSubcommand::List,
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
        Some(&settings),
    )
    .unwrap();
    let state_text = std::fs::read_to_string(installed.join("state.conf")).unwrap();
    assert!(state_text.contains("# legacy_opt_outs_migrated"));
    assert!(state_text.contains("com.pipit.developer-tools=disabled"));
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let dev = loaded
        .iter()
        .find(|plugin| plugin.package.id == dev_id)
        .unwrap();
    assert!(!dev.enabled);

    // Explicit CLI re-enable wins; the later GUI startup sync with the same
    // legacy settings must not re-disable it because the marker is persisted.
    run_plugin_cli_with_paths_and_settings(
        PluginSubcommand::Enable(dev_id.to_owned()),
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
        Some(&settings),
    )
    .unwrap();
    let report = crate::bundled_plugins::sync_bundled_plugins_in_with_data_and_settings(
        Some(&bundled),
        &installed,
        &workers,
        Some(&data),
        Some(&settings),
    );
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    let dev = loaded
        .iter()
        .find(|plugin| plugin.package.id == dev_id)
        .unwrap();
    let sys = loaded
        .iter()
        .find(|plugin| plugin.package.id == sys_id)
        .unwrap();
    assert!(dev.enabled, "CLI re-enable must survive later GUI sync");
    assert!(sys.enabled);
    let state_text = std::fs::read_to_string(installed.join("state.conf")).unwrap();
    assert!(!state_text.contains("com.pipit.developer-tools=disabled"));

    // Without an explicit re-enable, the later startup sync keeps the migrated
    // disabled state (marker already applied).
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn optional_uninstall_confirmation_message_lists_consequences() {
    let message = optional_uninstall_confirmation_message("翻译");
    for needle in [
        "翻译",
        "入口",
        "搜索来源",
        "不会再随应用启动自动安装",
        "AppKey/AppSecret",
        "设置",
        "缓存",
        "已卸载的内置插件",
        "恢复",
    ] {
        assert!(message.contains(needle), "missing {needle}: {message}");
    }
}
