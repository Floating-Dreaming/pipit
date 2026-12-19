use std::collections::HashMap;

use pipit_ui::{LauncherItem, SearchScopeChipItem};

use crate::commands::{Action, SearchResult};
use crate::plugin_packages::{
    InstalledPlugin, PluginActionSpec, expand_plugin_template, load_plugin_settings,
    plugin_setting_defaults,
};
use crate::settings::AppSettings;

pub const DEFAULT_PLACEHOLDER: &str = "搜索应用、文件、文件夹或命令…";
pub const MAX_REGISTERED_SCOPES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeSource {
    Core,
    BuiltinExtension,
    Plugin(String),
}

impl ScopeSource {
    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Core => "核心",
            Self::BuiltinExtension => "扩展",
            Self::Plugin(_) => "插件",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeProvider {
    All,
    Groups(&'static [&'static str]),
    FileContent,
    PluginScoped {
        plugin_id: String,
        scope_id: String,
        action: Option<PluginActionSpec>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeDescriptor {
    pub id: String,
    pub label: String,
    pub parent_id: Option<String>,
    pub keywords: Vec<String>,
    pub placeholder: String,
    pub pinned: bool,
    pub source: ScopeSource,
    pub provider: ScopeProvider,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedQuery {
    pub scope_id: String,
    pub effective_query: String,
    pub inline_triggered: bool,
}

#[derive(Debug, Clone)]
pub struct ScopeRegistry {
    scopes: Vec<ScopeDescriptor>,
    index_by_id: HashMap<String, usize>,
    plugin_setting_defaults: HashMap<String, HashMap<String, String>>,
}

impl Default for ScopeRegistry {
    fn default() -> Self {
        Self::build(&[], &AppSettings::default())
    }
}

impl ScopeRegistry {
    pub fn build(installed_plugins: &[InstalledPlugin], settings: &AppSettings) -> Self {
        let mut scopes = vec![
            ScopeDescriptor {
                id: "all".to_owned(),
                label: "全部".to_owned(),
                parent_id: None,
                keywords: Vec::new(),
                placeholder: DEFAULT_PLACEHOLDER.to_owned(),
                pinned: true,
                source: ScopeSource::Core,
                provider: ScopeProvider::All,
            },
            ScopeDescriptor {
                id: "apps".to_owned(),
                label: "应用".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["app", "yy", "应用"]),
                placeholder: "搜索已安装应用…".to_owned(),
                pinned: true,
                source: ScopeSource::Core,
                provider: ScopeProvider::Groups(&["应用"]),
            },
            ScopeDescriptor {
                id: "files".to_owned(),
                label: "文件".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["file", "wj", "文件"]),
                placeholder: "按文件名搜索文件…".to_owned(),
                pinned: true,
                source: ScopeSource::Core,
                provider: ScopeProvider::Groups(&["文件", "路径"]),
            },
            ScopeDescriptor {
                id: "folders".to_owned(),
                label: "文件夹".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["folder", "dir", "wjj", "文件夹"]),
                placeholder: "搜索文件夹…".to_owned(),
                pinned: true,
                source: ScopeSource::Core,
                provider: ScopeProvider::Groups(&["文件夹"]),
            },
            ScopeDescriptor {
                id: "content".to_owned(),
                label: "文件内容".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["in", "find", "nr", "内容"]),
                placeholder: "按文本内容搜索本地文件…".to_owned(),
                pinned: true,
                source: ScopeSource::Core,
                provider: ScopeProvider::FileContent,
            },
            ScopeDescriptor {
                id: "commands".to_owned(),
                label: "命令".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["cmd", "ml", "命令"]),
                placeholder: "搜索命令、计算、换算与系统动作…".to_owned(),
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&[
                    "命令",
                    "计算",
                    "换算",
                    "转换",
                    "窗口",
                    "窗口管理",
                    "系统",
                    "系统设置",
                    "Pipit",
                    "插件",
                ]),
            },
            ScopeDescriptor {
                id: "settings".to_owned(),
                label: "系统设置".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["settings", "sz", "shezhi", "设置", "系统设置"]),
                placeholder: "搜索系统设置页…".to_owned(),
                pinned: false,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&["系统设置"]),
            },
            ScopeDescriptor {
                id: "processes".to_owned(),
                label: "进程".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["kill", "proc", "jc", "进程"]),
                placeholder: "搜索运行中进程…".to_owned(),
                pinned: false,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&["进程"]),
            },
            ScopeDescriptor {
                id: "clipboard".to_owned(),
                label: "剪贴板".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["clip", "jqb", "jtb", "剪贴板", "剪切板"]),
                placeholder: "搜索剪贴板历史…".to_owned(),
                pinned: false,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&["剪贴板"]),
            },
            ScopeDescriptor {
                id: "web".to_owned(),
                label: "网页".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["web", "wy", "网页"]),
                placeholder: "输入关键词进行网页搜索或打开快捷链接…".to_owned(),
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&["网页", "快捷链接"]),
            },
            ScopeDescriptor {
                id: "pipit_settings".to_owned(),
                label: "软件设置".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["pipit", "rjsz", "软件设置", "pipit 设置"]),
                placeholder: "搜索 Pipit 软件设置与内置管理项…".to_owned(),
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                provider: ScopeProvider::Groups(&["Pipit"]),
            },
        ];

        let mut plugin_defaults_by_id = HashMap::new();
        for installed in installed_plugins {
            if !installed.enabled {
                continue;
            }
            let pkg = &installed.package;
            plugin_defaults_by_id.insert(pkg.id.clone(), plugin_setting_defaults(pkg));
            for scope in &pkg.scopes {
                if scopes.len() >= MAX_REGISTERED_SCOPES {
                    break;
                }
                let full_id = format!("{}:{}", pkg.id, scope.id);
                let parent_id = scope.parent.as_ref().map(|p| format!("{}:{}", pkg.id, p));
                let placeholder = if scope.placeholder.trim().is_empty() {
                    format!("搜索 {}…", scope.label)
                } else {
                    scope.placeholder.clone()
                };
                scopes.push(ScopeDescriptor {
                    id: full_id,
                    label: scope.label.clone(),
                    parent_id,
                    keywords: scope.keywords.iter().map(|k| k.to_lowercase()).collect(),
                    placeholder,
                    pinned: scope.pinned,
                    source: ScopeSource::Plugin(pkg.id.clone()),
                    provider: ScopeProvider::PluginScoped {
                        plugin_id: pkg.id.clone(),
                        scope_id: scope.id.clone(),
                        action: scope.action.clone(),
                    },
                });
            }
        }

        for scope in &mut scopes {
            if scope.id == "all" {
                scope.pinned = true;
            } else if let Some(&pinned) = settings.pinned_scopes.get(&scope.id) {
                scope.pinned = pinned;
            }
        }

        let mut index_by_id = HashMap::with_capacity(scopes.len());
        for (idx, scope) in scopes.iter().enumerate() {
            index_by_id.insert(scope.id.clone(), idx);
        }

        Self {
            scopes,
            index_by_id,
            plugin_setting_defaults: plugin_defaults_by_id,
        }
    }

    pub fn all_scopes(&self) -> &[ScopeDescriptor] {
        &self.scopes
    }

    pub fn get(&self, id: &str) -> Option<&ScopeDescriptor> {
        self.index_by_id.get(id).map(|&idx| &self.scopes[idx])
    }

    pub fn contains(&self, id: &str) -> bool {
        self.index_by_id.contains_key(id)
    }

    pub fn normalize_scope_id(&self, id: &str) -> String {
        if self.contains(id) {
            id.to_owned()
        } else {
            "all".to_owned()
        }
    }

    pub fn children_of(&self, parent_id: &str) -> Vec<&ScopeDescriptor> {
        self.scopes
            .iter()
            .filter(|s| s.parent_id.as_deref() == Some(parent_id))
            .collect()
    }

    /// Resolves effective scope & query using either a locked scope or
    /// bidirectional inline keyword matching (`<kw> <query>` and `<query> <kw>`).
    pub fn parse_scoped_query(&self, raw_query: &str, locked_scope_id: &str) -> ResolvedQuery {
        let trimmed = raw_query.trim();
        let locked = self.normalize_scope_id(locked_scope_id);
        if locked != "all" {
            return ResolvedQuery {
                scope_id: locked,
                effective_query: trimmed.to_owned(),
                inline_triggered: false,
            };
        }

        let tokens: Vec<(usize, usize, &str)> = token_spans(trimmed);
        if tokens.len() >= 2 {
            // 1. Check first token: `opencode 喂养`
            let first = tokens[0];
            if let Some(scope_id) = self.find_by_keyword(first.2) {
                let rest = trimmed[tokens[1].0..].trim();
                return ResolvedQuery {
                    scope_id: scope_id.to_owned(),
                    effective_query: rest.to_owned(),
                    inline_triggered: true,
                };
            }
            // 2. Check last token: `喂养 opencode`
            let last = tokens[tokens.len() - 1];
            if let Some(scope_id) = self.find_by_keyword(last.2) {
                let prev_end = tokens[tokens.len() - 2].1;
                let rest = trimmed[..prev_end].trim();
                return ResolvedQuery {
                    scope_id: scope_id.to_owned(),
                    effective_query: rest.to_owned(),
                    inline_triggered: true,
                };
            }
        }

        ResolvedQuery {
            scope_id: "all".to_owned(),
            effective_query: trimmed.to_owned(),
            inline_triggered: false,
        }
    }

    fn find_by_keyword(&self, token: &str) -> Option<&str> {
        let lower = token.to_lowercase();
        self.scopes
            .iter()
            .find(|s| s.id != "all" && s.keywords.iter().any(|kw| kw == &lower))
            .map(|s| s.id.as_str())
    }

    pub fn active_ancestor_id<'a>(&'a self, active_scope_id: &'a str) -> Option<&'a str> {
        let scope = self.get(active_scope_id)?;
        if let Some(ref parent) = scope.parent_id {
            Some(parent.as_str())
        } else {
            Some(scope.id.as_str())
        }
    }

    #[cfg(test)]
    pub fn primary_chips(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        self.primary_chips_with_overrides(all_results, active_scope_id, &[])
    }

    pub fn primary_chips_with_overrides(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
        count_overrides: &[(&str, usize)],
    ) -> Vec<SearchScopeChipItem> {
        let active = self.normalize_scope_id(active_scope_id);
        let active_ancestor = self.active_ancestor_id(&active).unwrap_or("all");

        let mut chips = Vec::new();
        for scope in &self.scopes {
            let include = if scope.id == "all" {
                true
            } else if scope.parent_id.is_none() {
                scope.pinned || scope.id == active || scope.id == active_ancestor
            } else {
                // Child scopes appear in primary bar when pinned by user
                scope.pinned
            };
            if !include {
                continue;
            }
            let count = count_overrides
                .iter()
                .find(|(id, _)| *id == scope.id.as_str())
                .map_or_else(
                    || self.count_for_scope(all_results, &scope.id),
                    |(_, count)| *count,
                );
            chips.push(SearchScopeChipItem {
                key: scope.id.clone(),
                label: scope.label.clone(),
                count,
                active: scope.id == active
                    || (scope.parent_id.is_none()
                        && scope.id == active_ancestor
                        && !self
                            .get(&active)
                            .is_some_and(|s| s.pinned && s.parent_id.is_some())),
            });
        }
        chips
    }

    pub fn sub_scope_chips(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        let Some(active) = self.get(active_scope_id) else {
            return Vec::new();
        };
        let root_parent_id = if let Some(ref parent_id) = active.parent_id {
            parent_id.as_str()
        } else if !self.children_of(&active.id).is_empty() {
            active.id.as_str()
        } else {
            return Vec::new();
        };

        let Some(parent) = self.get(root_parent_id) else {
            return Vec::new();
        };
        let children = self.children_of(root_parent_id);
        if children.is_empty() {
            return Vec::new();
        }

        let mut chips = Vec::with_capacity(children.len() + 1);
        chips.push(SearchScopeChipItem {
            key: parent.id.clone(),
            label: format!("全部 {}", parent.label),
            count: self.count_for_scope(all_results, &parent.id),
            active: active_scope_id == parent.id,
        });
        for child in children {
            chips.push(SearchScopeChipItem {
                key: child.id.clone(),
                label: child.label.clone(),
                count: self.count_for_scope(all_results, &child.id),
                active: active_scope_id == child.id,
            });
        }
        chips
    }

    pub fn cycle_primary_scope(&self, current_id: &str, delta: isize) -> String {
        let keys: Vec<&str> = self
            .scopes
            .iter()
            .filter(|s| s.id == "all" || s.pinned || s.id == current_id)
            .map(|s| s.id.as_str())
            .collect();
        if keys.is_empty() {
            return "all".to_owned();
        }
        let pos = keys.iter().position(|&k| k == current_id).unwrap_or(0) as isize;
        let len = keys.len() as isize;
        let next = (pos + delta).rem_euclid(len) as usize;
        keys[next].to_owned()
    }

    pub fn count_for_scope(&self, all_results: &[SearchResult], scope_id: &str) -> usize {
        let Some(scope) = self.get(scope_id) else {
            return 0;
        };
        match &scope.provider {
            ScopeProvider::All => all_results.len(),
            ScopeProvider::FileContent => all_results
                .iter()
                .filter(|r| r.item.group == "文件内容")
                .count(),
            ScopeProvider::Groups(groups) => all_results
                .iter()
                .filter(|r| groups.contains(&r.item.group.as_str()))
                .count(),
            ScopeProvider::PluginScoped { plugin_id, .. } => {
                let children = self.children_of(scope_id);
                if children.is_empty() {
                    all_results
                        .iter()
                        .filter(|r| r.plugin_id.as_deref() == Some(plugin_id.as_str()))
                        .count()
                } else {
                    all_results
                        .iter()
                        .filter(|r| {
                            r.plugin_id.as_deref() == Some(plugin_id.as_str())
                                || children.iter().any(|c| match &c.provider {
                                    ScopeProvider::PluginScoped {
                                        plugin_id: child_pid,
                                        ..
                                    } => r.plugin_id.as_deref() == Some(child_pid.as_str()),
                                    _ => false,
                                })
                        })
                        .count()
                }
            }
        }
    }

    pub fn filter_results(
        &self,
        all_results: &[SearchResult],
        scope_id: &str,
    ) -> Vec<SearchResult> {
        let Some(scope) = self.get(scope_id) else {
            return all_results.to_vec();
        };
        match &scope.provider {
            ScopeProvider::All => all_results.to_vec(),
            ScopeProvider::FileContent => all_results
                .iter()
                .filter(|r| r.item.group == "文件内容")
                .cloned()
                .collect(),
            ScopeProvider::Groups(groups) => all_results
                .iter()
                .filter(|r| groups.contains(&r.item.group.as_str()))
                .cloned()
                .collect(),
            ScopeProvider::PluginScoped { plugin_id, .. } => {
                let plugin_matches: Vec<SearchResult> = all_results
                    .iter()
                    .filter(|r| r.plugin_id.as_deref() == Some(plugin_id.as_str()))
                    .cloned()
                    .collect();
                plugin_matches
            }
        }
    }

    pub fn build_plugin_scope_results(
        &self,
        scope_id: &str,
        effective_query: &str,
    ) -> Vec<SearchResult> {
        let Some(scope) = self.get(scope_id) else {
            return Vec::new();
        };
        let mut results = Vec::new();
        let children = self.children_of(scope_id);

        if let ScopeProvider::PluginScoped {
            plugin_id,
            scope_id: raw_id,
            action,
        } = &scope.provider
        {
            if let Some(action_spec) = action {
                let mut settings = self
                    .plugin_setting_defaults
                    .get(plugin_id)
                    .cloned()
                    .unwrap_or_default();
                settings.extend(load_plugin_settings(plugin_id));
                let result_action =
                    match action_spec {
                        PluginActionSpec::OpenUrl(tpl) => Action::OpenUri(expand_plugin_template(
                            tpl,
                            effective_query,
                            &settings,
                            true,
                        )),
                        PluginActionSpec::CopyText(tpl) => Action::CopyText(
                            expand_plugin_template(tpl, effective_query, &settings, false),
                        ),
                        PluginActionSpec::FillQuery(tpl) => Action::FillQuery(
                            expand_plugin_template(tpl, effective_query, &settings, false),
                        ),
                    };
                let subtitle = if effective_query.is_empty() {
                    format!("作用域：{raw_id} · 输入关键词后执行")
                } else {
                    format!("在「{}」中检索：{effective_query}", scope.label)
                };
                results.push(SearchResult {
                    item: LauncherItem {
                        id: 0,
                        title: if effective_query.is_empty() {
                            scope.label.clone()
                        } else {
                            format!("{}: {effective_query}", scope.label)
                        },
                        subtitle,
                        description: String::new(),
                        group: scope.label.clone(),
                        icon_text: "插".to_owned(),
                        icon_kind: "plugin".to_owned(),
                        accent: 0,
                        shortcut: "Enter".to_owned(),
                        icon: None,
                        is_header: false,
                    },
                    action: result_action,
                    plugin_id: Some(plugin_id.clone()),
                    telemetry_id: None,
                });
            }

            // Include child scope launchers when browsing a parent scope
            for child in children {
                let child_results = self.build_plugin_scope_results(&child.id, effective_query);
                results.extend(child_results);
            }
        }
        results
    }
}

fn token_spans(input: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (idx, ch) in input.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                spans.push((s, idx, &input[s..idx]));
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        spans.push((s, input.len(), &input[s..]));
    }
    spans
}

fn vec_owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_packages::parse_package;

    fn agent_registry(pin_opencode: bool) -> ScopeRegistry {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.agent
name = Agent 会话
version = 1.0.0
kind = command
[scope.agent]
label = Agent 会话
keywords = agent, hh, 会话
pinned = true
[scope.opencode]
label = OpenCode
parent = agent
keywords = opencode, oc
action = copy_text
value = opencode:{query}
[scope.codex]
label = Codex
parent = agent
keywords = codex, cx
action = copy_text
value = codex:{query}
",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
        }];
        let mut settings = AppSettings::default();
        if pin_opencode {
            settings
                .pinned_scopes
                .insert("com.example.agent:opencode".to_owned(), true);
        }
        ScopeRegistry::build(&installed, &settings)
    }

    #[test]
    fn parses_bidirectional_scope_keywords() {
        let reg = agent_registry(false);

        let suffix = reg.parse_scoped_query("喂养 opencode", "all");
        assert_eq!(suffix.scope_id, "com.example.agent:opencode");
        assert_eq!(suffix.effective_query, "喂养");
        assert!(suffix.inline_triggered);

        let prefix = reg.parse_scoped_query("opencode 喂养", "all");
        assert_eq!(prefix.scope_id, "com.example.agent:opencode");
        assert_eq!(prefix.effective_query, "喂养");
        assert!(prefix.inline_triggered);

        let folders = reg.parse_scoped_query("喂养 wjj", "all");
        assert_eq!(folders.scope_id, "folders");
        assert_eq!(folders.effective_query, "喂养");

        let content = reg.parse_scoped_query("喂养 nr", "all");
        assert_eq!(content.scope_id, "content");
        assert_eq!(content.effective_query, "喂养");

        let proc_q = reg.parse_scoped_query("喂养 jc", "all");
        assert_eq!(proc_q.scope_id, "processes");
        assert_eq!(proc_q.effective_query, "喂养");

        let plain = reg.parse_scoped_query("系统 蓝牙", "all");
        assert_eq!(plain.scope_id, "all");
        assert_eq!(plain.effective_query, "系统 蓝牙");
        assert!(!plain.inline_triggered);
    }

    #[test]
    fn locked_scope_keeps_raw_query_intact() {
        let reg = agent_registry(false);
        let resolved = reg.parse_scoped_query("opencode 喂养", "files");
        assert_eq!(resolved.scope_id, "files");
        assert_eq!(resolved.effective_query, "opencode 喂养");
        assert!(!resolved.inline_triggered);
    }

    #[test]
    fn builds_two_level_sub_scope_chips_and_pinning() {
        let reg = agent_registry(false);
        assert!(reg.sub_scope_chips(&[], "apps").is_empty());

        let parent_subs = reg.sub_scope_chips(&[], "com.example.agent:agent");
        assert_eq!(parent_subs.len(), 3);
        assert_eq!(parent_subs[0].label, "全部 Agent 会话");
        assert!(parent_subs[0].active);
        assert_eq!(parent_subs[1].label, "OpenCode");
        assert_eq!(parent_subs[2].label, "Codex");

        let child_subs = reg.sub_scope_chips(&[], "com.example.agent:opencode");
        assert_eq!(child_subs.len(), 3);
        assert!(!child_subs[0].active);
        assert!(child_subs[1].active);

        let primary_unpinned = reg.primary_chips(&[], "all");
        assert!(
            !primary_unpinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );

        let reg_pinned = agent_registry(true);
        let primary_pinned = reg_pinned.primary_chips(&[], "all");
        assert!(
            primary_pinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );
    }

    #[test]
    fn builds_declarative_results_for_plugin_scope_and_children() {
        let reg = agent_registry(false);
        let child_results = reg.build_plugin_scope_results("com.example.agent:opencode", "喂养");
        assert_eq!(child_results.len(), 1);
        assert_eq!(
            child_results[0].action,
            Action::CopyText("opencode:喂养".to_owned())
        );

        let parent_results = reg.build_plugin_scope_results("com.example.agent:agent", "喂养");
        assert_eq!(parent_results.len(), 2);
    }

    #[test]
    fn plugin_scope_fill_query_expands_declared_setting_defaults() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.scope-defaults
name = Scope Defaults
version = 1.0.0
kind = command
[setting.prefix]
label = 前缀
default = base64
[scope.convert]
label = 转换
keywords = convdemo
action = fill_query
value = {setting.prefix} {query}
",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
        }];
        let reg = ScopeRegistry::build(&installed, &AppSettings::default());
        let results = reg.build_plugin_scope_results("com.example.scope-defaults:convert", "");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].action, Action::FillQuery("base64 ".into()));
    }

    #[test]
    fn system_settings_scope_routes_keywords_and_filters_settings_group() {
        let reg = agent_registry(false);
        assert!(reg.contains("settings"));

        let prefix = reg.parse_scoped_query("sz 显示", "all");
        assert_eq!(prefix.scope_id, "settings");
        assert_eq!(prefix.effective_query, "显示");
        assert!(prefix.inline_triggered);

        let suffix = reg.parse_scoped_query("显示 settings", "all");
        assert_eq!(suffix.scope_id, "settings");
        assert_eq!(suffix.effective_query, "显示");
        assert!(suffix.inline_triggered);

        let page = SearchResult {
            item: LauncherItem {
                id: 1,
                title: "显示设置".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "系统设置".into(),
                icon_text: String::new(),
                icon_kind: "settings".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenUri("ms-settings:display".into()),
            plugin_id: None,
            telemetry_id: None,
        };
        let web = SearchResult {
            item: LauncherItem {
                id: 2,
                title: "网页结果".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "网页".into(),
                icon_text: String::new(),
                icon_kind: "web".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenUri("https://example.com".into()),
            plugin_id: None,
            telemetry_id: None,
        };

        let filtered = reg.filter_results(&[page, web], "settings");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].item.group, "系统设置");
    }

    #[test]
    fn software_settings_scope_is_pinned_after_web_and_filters_pipit_group() {
        let reg = agent_registry(false);
        let scope = reg.get("pipit_settings").expect("software settings scope");
        assert!(scope.pinned);
        assert_eq!(scope.label, "软件设置");
        assert_eq!(scope.provider, ScopeProvider::Groups(&["Pipit"]));

        let chips = reg.primary_chips(&[], "all");
        let keys = chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>();
        let pipit_pos = keys
            .iter()
            .position(|key| *key == "pipit_settings")
            .expect("software settings chip must be pinned");
        let web_pos = keys.iter().position(|key| *key == "web").unwrap();
        assert!(
            pipit_pos > web_pos,
            "software settings should be the last core tab"
        );

        let prefix = reg.parse_scoped_query("rjsz 剪贴板", "all");
        assert_eq!(prefix.scope_id, "pipit_settings");
        assert_eq!(prefix.effective_query, "剪贴板");
        assert!(prefix.inline_triggered);

        let pipit = SearchResult {
            item: LauncherItem {
                id: 1,
                title: "清空剪贴板历史".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "Pipit".into(),
                icon_text: String::new(),
                icon_kind: "clipboard".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::ClearClipboard,
            plugin_id: None,
            telemetry_id: None,
        };
        let app = SearchResult {
            item: LauncherItem {
                id: 2,
                title: "Clipboard App".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "应用".into(),
                icon_text: String::new(),
                icon_kind: "app".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenPath(std::path::PathBuf::from(r"C:\Apps\Clipboard.lnk")),
            plugin_id: None,
            telemetry_id: None,
        };
        let filtered = reg.filter_results(&[pipit, app], "pipit_settings");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].item.group, "Pipit");
    }

    #[test]
    fn primary_chips_with_overrides_preserve_other_tab_counts() {
        let reg = ScopeRegistry::build(&[], &AppSettings::default());
        let app = SearchResult {
            item: LauncherItem {
                id: 1,
                title: "Code".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "应用".into(),
                icon_text: String::new(),
                icon_kind: "app".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenPath(std::path::PathBuf::from(r"C:\Apps\Code.lnk")),
            plugin_id: None,
            telemetry_id: None,
        };
        let file = SearchResult {
            item: LauncherItem {
                id: 2,
                title: "code.rs".into(),
                subtitle: String::new(),
                description: String::new(),
                group: "文件".into(),
                icon_text: String::new(),
                icon_kind: "file".into(),
                accent: 1,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::OpenPath(std::path::PathBuf::from(r"C:\code.rs")),
            plugin_id: None,
            telemetry_id: None,
        };
        let base = vec![app, file];
        let chips = reg.primary_chips_with_overrides(
            &base,
            "processes",
            &[("processes", 4), ("content", 7), ("clipboard", 2)],
        );
        let count_of = |key: &str| chips.iter().find(|c| c.key == key).map(|c| c.count);
        assert_eq!(count_of("all"), Some(2));
        assert_eq!(count_of("apps"), Some(1));
        assert_eq!(count_of("files"), Some(1));
        assert_eq!(count_of("processes"), Some(4));
        assert_eq!(count_of("content"), Some(7));
    }
}
