//! Plugin CLI subcommand helpers (validate/install/pack/init/list/...).
//! Path resolution stays in the shell; this module operates on paths passed in.

use std::path::Path;

use crate::cli::PluginSubcommand;
use crate::settings::AppSettings;
use crate::{bundled_plugins, plugin_packages, plugin_runtime};

pub fn plugin_subcommand_triggers_sync(subcmd: &PluginSubcommand) -> bool {
    !matches!(
        subcmd,
        PluginSubcommand::Validate(_)
            | PluginSubcommand::Pack { .. }
            | PluginSubcommand::Init { .. }
    )
}

pub fn format_plugin_list_entry(item: &plugin_packages::InstalledPlugin) -> String {
    let status = if item.enabled { "enabled" } else { "disabled" };
    let source = if item.bundled { "bundled" } else { "user" };
    let bundled_policy = match item.bundled_policy {
        Some(bundled_plugins::BundledPolicy::Required) => "required",
        Some(bundled_plugins::BundledPolicy::Optional) => "optional",
        None => "none",
    };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{} commands\tbundled={}\tsource={}",
        item.package.id,
        item.package.version,
        status,
        item.package.kind.label(),
        item.package.runtime.label(),
        item.package.commands.len(),
        bundled_policy,
        source
    )
}

pub fn warn_bundled_sync(report: &bundled_plugins::BundledSyncReport) {
    if let Some(warning) = report.warning_message() {
        eprintln!("pipit: {warning}");
    }
}

pub fn optional_uninstall_confirmation_message(name: &str) -> String {
    format!(
        "确定卸载内置插件「{name}」吗？\n\n卸载后，该插件的入口与搜索来源会立即消失，且不会再随应用启动自动安装；本机已保存的 AppKey/AppSecret、设置与缓存数据会一并清除。\n\n之后可在插件中心底部的「已卸载的内置插件」中恢复，恢复后需要重新配置。"
    )
}

pub fn run_plugin_cli_with_paths(
    subcmd: PluginSubcommand,
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    run_plugin_cli_with_paths_and_settings(
        subcmd,
        bundled_dir,
        installed_dir,
        worker_dir,
        data_dir,
        None,
    )
}

/// Same as [`run_plugin_cli_with_paths`], but runs the shared bundled sync
/// with the current settings so the one-time legacy opt-out migration also
/// happens for CLI invocations (before the first GUI launch processes the
/// subcommand). An explicit `pipit plugin enable` after the migration keeps
/// its state because the marker is already persisted.
pub fn run_plugin_cli_with_paths_and_settings(
    subcmd: PluginSubcommand,
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
    settings: Option<&AppSettings>,
) -> Result<(), String> {
    if plugin_subcommand_triggers_sync(&subcmd) {
        let report = bundled_plugins::sync_bundled_plugins_in_with_data_and_settings(
            bundled_dir,
            installed_dir,
            worker_dir,
            data_dir,
            settings,
        );
        warn_bundled_sync(&report);
    }
    match subcmd {
        PluginSubcommand::Validate(path) => {
            let (pkg, _) = plugin_packages::validate_package_file(&path)?;
            println!(
                "VALID {} v{} ({}, {} commands, {} scopes, {} pages, permissions: {})",
                pkg.id,
                pkg.version,
                pkg.runtime.label(),
                pkg.commands.len(),
                pkg.scopes.len(),
                pkg.pages.len(),
                pkg.permissions.summary()
            );
            Ok(())
        }
        PluginSubcommand::Install(path) => {
            let bundled_ids = bundled_plugins::trusted_bundled_ids_in(bundled_dir);
            let pkg = bundled_plugins::install_package_with_bundled_policy(
                &path,
                installed_dir,
                worker_dir,
                &bundled_ids,
            )?;
            println!(
                "INSTALLED {} ({} v{}, {} commands)",
                pkg.id,
                pkg.name,
                pkg.version,
                pkg.commands.len()
            );
            Ok(())
        }
        PluginSubcommand::Pack { dir, out } => {
            let (out_path, pkg) = plugin_packages::pack_plugin_directory(&dir, out.as_deref())?;
            println!(
                "PACKED {} -> {} (v{}, runtime={})",
                pkg.id,
                out_path.display(),
                pkg.version,
                pkg.runtime.label()
            );
            Ok(())
        }
        PluginSubcommand::Init { dir, wasm } => {
            let manifest_path = plugin_packages::init_plugin_directory(&dir, wasm)?;
            println!(
                "INITIALIZED {} (runtime={})",
                manifest_path.display(),
                if wasm { "wasm" } else { "declarative" }
            );
            Ok(())
        }
        PluginSubcommand::List => {
            let installed = bundled_plugins::load_installed_with_bundled_dir(
                bundled_dir,
                installed_dir,
                worker_dir,
            );
            if installed.is_empty() {
                println!("No plugins installed.");
                return Ok(());
            }
            for item in installed {
                println!("{}", format_plugin_list_entry(&item));
            }
            Ok(())
        }
        PluginSubcommand::Smoke {
            id,
            scope,
            query,
            limit,
        } => {
            let plugin = bundled_plugins::load_installed_with_bundled_dir(
                bundled_dir,
                installed_dir,
                worker_dir,
            )
            .into_iter()
            .find(|item| item.enabled && item.package.id == id)
            .ok_or_else(|| format!("enabled plugin `{id}` is not installed"))?;
            let items = plugin_runtime::smoke_query(&plugin, &scope, &query, limit)?;
            println!("QUERIED {id} scope={scope} count={}", items.len());
            for item in items {
                println!(
                    "{}\t{}\t{}\t{}\t{}",
                    item.id, item.title, item.subtitle, item.action_kind, item.action_value
                );
            }
            Ok(())
        }
        PluginSubcommand::Enable(id) => {
            plugin_packages::set_plugin_enabled_in(installed_dir, &id, true)?;
            println!("ENABLED {id}");
            Ok(())
        }
        PluginSubcommand::Disable(id) => {
            plugin_packages::set_plugin_enabled_in(installed_dir, &id, false)?;
            println!("DISABLED {id}");
            Ok(())
        }
        PluginSubcommand::Uninstall(id) => {
            let trusted_bundled = bundled_plugins::trusted_bundled_packages_in(bundled_dir);
            bundled_plugins::uninstall_plugin_with_bundled_policy(
                &id,
                installed_dir,
                worker_dir,
                data_dir,
                &trusted_bundled,
            )?;
            println!("UNINSTALLED {id}");
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "tests/plugin_cli.rs"]
mod tests;
