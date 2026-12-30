//! Declarative host-rendered plugin pages (`list` and `detail`).

use std::collections::HashMap;

use pipit_protocol::{LauncherPage, PageActionItem, PageRowItem};

use crate::commands::Action;
use crate::plugin_packages::{
    InstalledPlugin, PluginActionSpec, PluginPageKind, PluginPageSpec, PluginSettingsCache,
    expand_plugin_template, plugin_visual,
};

pub fn find_page<'a>(
    installed: &'a [InstalledPlugin],
    plugin_id: &str,
    page_id: &str,
) -> Option<(&'a InstalledPlugin, &'a PluginPageSpec)> {
    let plugin = installed
        .iter()
        .find(|p| p.enabled && p.package.id == plugin_id)?;
    let page = plugin.package.pages.iter().find(|p| p.id == page_id)?;
    Some((plugin, page))
}

pub fn build_plugin_page_model(
    installed: &[InstalledPlugin],
    cache: &PluginSettingsCache,
    plugin_id: &str,
    page_id: &str,
    filter: &str,
    selected: Option<u64>,
    status_override: Option<&str>,
) -> Option<(LauncherPage, Option<u64>)> {
    let (plugin, spec) = find_page(installed, plugin_id, page_id)?;
    let empty = HashMap::new();
    let settings = cache.get(plugin_id).unwrap_or(&empty);
    let (default_icon_kind, default_icon_text, default_accent) = plugin_visual(&plugin.package);

    let actions: Vec<PageActionItem> = spec
        .actions
        .iter()
        .map(|act| PageActionItem {
            key: act.id.clone(),
            label: act.label.clone(),
            primary: act.primary,
            danger: act.danger,
            align_right: false,
        })
        .collect();

    match spec.kind {
        PluginPageKind::List => {
            let filter_lower = filter.trim().to_lowercase();
            let mut rows = Vec::new();
            for (idx, item) in spec.items.iter().enumerate() {
                if !filter_lower.is_empty()
                    && !item.title.to_lowercase().contains(&filter_lower)
                    && !item.subtitle.to_lowercase().contains(&filter_lower)
                {
                    continue;
                }
                rows.push(PageRowItem {
                    id: idx as u64,
                    title: item.title.clone(),
                    subtitle: item.subtitle.clone(),
                    icon_kind: item
                        .icon
                        .clone()
                        .unwrap_or_else(|| default_icon_kind.clone()),
                    icon_text: default_icon_text.clone(),
                    accent: default_accent,
                    selected: false,
                    pinned: false,
                    previewable: false,
                    icon: None,
                });
            }
            let selected_index = selected
                .and_then(|id| rows.iter().position(|r| r.id == id))
                .or_else(|| (!rows.is_empty()).then_some(0));
            let effective_selected = selected_index.and_then(|i| rows.get(i).map(|r| r.id));
            if let Some(idx) = selected_index {
                rows[idx].selected = true;
            }
            let status = status_override
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{} 项 · Enter 执行 · Esc 返回", rows.len()));
            let page = LauncherPage {
                kind: "plugin_list".to_owned(),
                title: spec.title.clone(),
                subtitle: if spec.subtitle.is_empty() {
                    format!("来自插件「{}」", plugin.package.name)
                } else {
                    spec.subtitle.clone()
                },
                filter: filter.to_owned(),
                placeholder_filter: if spec.placeholder.is_empty() {
                    "输入关键词筛选…".to_owned()
                } else {
                    spec.placeholder.clone()
                },
                status,
                actions,
                rows,
                selected_row: selected_index.map_or(-1, |i| i as i32),
                ..LauncherPage::default()
            };
            Some((page, effective_selected))
        }
        PluginPageKind::Detail => {
            let body = expand_plugin_template(&spec.body, "", settings, false);
            let status = status_override
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{} · Esc 返回", plugin.package.name));
            let page = LauncherPage {
                kind: "plugin_detail".to_owned(),
                title: spec.title.clone(),
                subtitle: if spec.subtitle.is_empty() {
                    format!("来自插件「{}」", plugin.package.name)
                } else {
                    spec.subtitle.clone()
                },
                output: body,
                status,
                actions,
                ..LauncherPage::default()
            };
            Some((page, None))
        }
    }
}

pub fn resolve_page_item_action(
    installed: &[InstalledPlugin],
    cache: &PluginSettingsCache,
    plugin_id: &str,
    page_id: &str,
    item_id: u64,
) -> Option<Action> {
    let (_, spec) = find_page(installed, plugin_id, page_id)?;
    let item = spec.items.get(item_id as usize)?;
    let empty = HashMap::new();
    let settings = cache.get(plugin_id).unwrap_or(&empty);
    Some(spec_to_action(plugin_id, &item.action, settings))
}

pub fn resolve_page_toolbar_action(
    installed: &[InstalledPlugin],
    cache: &PluginSettingsCache,
    plugin_id: &str,
    page_id: &str,
    action_key: &str,
) -> Option<Action> {
    let (_, spec) = find_page(installed, plugin_id, page_id)?;
    let act = spec.actions.iter().find(|a| a.id == action_key)?;
    let empty = HashMap::new();
    let settings = cache.get(plugin_id).unwrap_or(&empty);
    Some(spec_to_action(plugin_id, &act.action, settings))
}

fn spec_to_action(
    plugin_id: &str,
    spec: &PluginActionSpec,
    settings: &HashMap<String, String>,
) -> Action {
    match spec {
        PluginActionSpec::OpenUrl(tpl) => {
            Action::OpenUri(expand_plugin_template(tpl, "", settings, true))
        }
        PluginActionSpec::CopyText(tpl) => {
            Action::CopyText(expand_plugin_template(tpl, "", settings, false))
        }
        PluginActionSpec::FillQuery(tpl) => {
            Action::FillQuery(expand_plugin_template(tpl, "", settings, false))
        }
        PluginActionSpec::OpenPage(target_page_id) => Action::OpenPluginPage {
            plugin_id: plugin_id.to_owned(),
            page_id: target_page_id.clone(),
        },
        PluginActionSpec::Notify(text) => Action::Notify {
            title: String::new(),
            body: expand_plugin_template(text, "", settings, false),
        },
        PluginActionSpec::PluginCommand(command_id) => Action::PluginCommand {
            plugin_id: plugin_id.to_owned(),
            command_id: command_id.clone(),
            argument: String::new(),
        },
    }
}
