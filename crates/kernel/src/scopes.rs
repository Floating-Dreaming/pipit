use std::collections::HashMap;

use pipit_protocol::{LauncherItem, SearchScopeChipItem};

use crate::commands::{Action, SearchResult};
use crate::plugin_packages::{
    InstalledPlugin, KeywordConflict, PluginActionSpec, PluginSettingsCache, PluginSurface,
    detect_keyword_conflicts, expand_plugin_template, plugin_setting_defaults, plugin_visual,
};
use crate::settings::AppSettings;

/// 标签条（含二级分类条）集中可见性判断：至少需要 2 个有命中的 scope，
/// 且所有 scope 的命中总数达到 `SCOPE_TABS_MIN_RESULTS`。
fn scope_bar_visible(total_hits: usize, non_empty_scopes: usize) -> bool {
    total_hits >= SCOPE_TABS_MIN_RESULTS && non_empty_scopes >= 2
}

pub const DEFAULT_PLACEHOLDER: &str = "搜索应用、文件、文件夹或命令…";
pub const MAX_REGISTERED_SCOPES: usize = 128;
/// 当查询在所有 scope 中的命中总数低于该阈值时，隐藏标签条并按平铺列表展示全部结果，
/// 避免少量结果被拆成多个分类。
pub const SCOPE_TABS_MIN_RESULTS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeSource {
    Core,
    BuiltinExtension,
    Plugin(String),
}

impl ScopeSource {
    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Core | Self::BuiltinExtension => "内置",
            Self::Plugin(_) => "插件",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeProvider {
    All,
    Groups(&'static [&'static str]),
    PluginScoped {
        plugin_id: String,
        scope_id: String,
        action: Option<PluginActionSpec>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeSuggest {
    pub label: Option<String>,
    pub priority: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeDescriptor {
    pub id: String,
    pub label: String,
    pub parent_id: Option<String>,
    pub keywords: Vec<String>,
    pub placeholder: String,
    pub icon_kind: String,
    pub icon_accent: u8,
    pub pinned: bool,
    pub source: ScopeSource,
    pub provider: ScopeProvider,
    pub suggest: Option<ScopeSuggest>,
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
    plugin_settings_cache: PluginSettingsCache,
    plugin_names: HashMap<String, String>,
}

impl Default for ScopeRegistry {
    fn default() -> Self {
        Self::build(&[], &AppSettings::default())
    }
}

impl ScopeRegistry {
    pub fn build(installed_plugins: &[InstalledPlugin], settings: &AppSettings) -> Self {
        Self::build_with_cache(installed_plugins, settings, &HashMap::new())
    }

    pub fn build_with_cache(
        installed_plugins: &[InstalledPlugin],
        settings: &AppSettings,
        settings_cache: &PluginSettingsCache,
    ) -> Self {
        let mut scopes = vec![
            ScopeDescriptor {
                id: "all".to_owned(),
                label: "全部".to_owned(),
                parent_id: None,
                keywords: Vec::new(),
                placeholder: DEFAULT_PLACEHOLDER.to_owned(),
                icon_kind: "search".to_owned(),
                icon_accent: 0,
                pinned: true,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::All,
            },
            ScopeDescriptor {
                id: "apps".to_owned(),
                label: "应用".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["app", "yy", "应用"]),
                placeholder: "搜索已安装应用…".to_owned(),
                icon_kind: "app".to_owned(),
                icon_accent: 0,
                pinned: true,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::Groups(&["应用"]),
            },
            ScopeDescriptor {
                id: "files".to_owned(),
                label: "文件".to_owned(),
                parent_id: None,
                keywords: vec_owned(&[
                    "file",
                    "wj",
                    "文件",
                    "folder",
                    "dir",
                    "wjj",
                    "文件夹",
                    "in",
                    "find",
                ]),
                placeholder: "按文件名、目录或文件内容搜索…".to_owned(),
                icon_kind: "file".to_owned(),
                icon_accent: 2,
                pinned: true,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::Groups(&["文件", "文件夹", "路径", "文件内容"]),
            },
            ScopeDescriptor {
                id: "tools".to_owned(),
                label: "开发者工具".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["tool", "dev", "kfgj", "gj", "工具", "开发者工具"]),
                placeholder: "搜索计算、换算、开发工具与插件命令…".to_owned(),
                icon_kind: "convert".to_owned(),
                icon_accent: 5,
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                suggest: None,
                provider: ScopeProvider::Groups(&["工具", "计算", "换算", "转换", "插件"]),
            },
            ScopeDescriptor {
                id: "clipboard".to_owned(),
                label: "剪贴板".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["clip", "jqb", "jtb", "剪贴板", "剪切板"]),
                placeholder: "搜索剪贴板历史…".to_owned(),
                icon_kind: "clipboard".to_owned(),
                icon_accent: 4,
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                suggest: None,
                provider: ScopeProvider::Groups(&["剪贴板"]),
            },
            ScopeDescriptor {
                id: "system".to_owned(),
                label: "系统工具".to_owned(),
                parent_id: None,
                keywords: vec_owned(&[
                    "sys",
                    "xt",
                    "win",
                    "ck",
                    "窗口",
                    "kill",
                    "proc",
                    "jc",
                    "进程",
                    "settings",
                    "sz",
                    "shezhi",
                    "系统设置",
                    "pipit",
                    "rjsz",
                    "软件设置",
                ]),
                placeholder: "搜索系统设置、窗口、进程、电源与软件设置…".to_owned(),
                icon_kind: "system".to_owned(),
                icon_accent: 1,
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                suggest: None,
                provider: ScopeProvider::Groups(&[
                    "系统",
                    "系统设置",
                    "窗口",
                    "窗口管理",
                    "进程",
                    "命令",
                    "Pipit",
                ]),
            },
            ScopeDescriptor {
                id: "web".to_owned(),
                label: "网页".to_owned(),
                parent_id: None,
                keywords: vec_owned(&["web", "wy", "网页"]),
                placeholder: "输入关键词进行网页搜索或打开快捷链接…".to_owned(),
                icon_kind: "web".to_owned(),
                icon_accent: 5,
                pinned: true,
                source: ScopeSource::BuiltinExtension,
                suggest: None,
                provider: ScopeProvider::Groups(&["网页", "快捷链接"]),
            },
        ];
        scopes.extend([
            ScopeDescriptor {
                id: "files:folders".to_owned(),
                label: "文件夹".to_owned(),
                parent_id: Some("files".to_owned()),
                keywords: vec_owned(&["folders", "folder-name"]),
                placeholder: "按文件夹名称搜索……".to_owned(),
                icon_kind: "folder".to_owned(),
                icon_accent: 2,
                pinned: false,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::Groups(&["文件夹"]),
            },
            ScopeDescriptor {
                id: "files:names".to_owned(),
                label: "名称".to_owned(),
                parent_id: Some("files".to_owned()),
                keywords: vec_owned(&["filename", "name", "名称"]),
                placeholder: "按文件或文件夹名称搜索……".to_owned(),
                icon_kind: "file".to_owned(),
                icon_accent: 2,
                pinned: false,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::Groups(&["文件", "路径"]),
            },
            ScopeDescriptor {
                id: "files:content".to_owned(),
                label: "内容".to_owned(),
                parent_id: Some("files".to_owned()),
                keywords: vec_owned(&["content", "nr", "内容"]),
                placeholder: "搜索文本文件内容……".to_owned(),
                icon_kind: "content".to_owned(),
                icon_accent: 2,
                pinned: false,
                source: ScopeSource::Core,
                suggest: None,
                provider: ScopeProvider::Groups(&["文件内容"]),
            },
        ]);

        let mut resolved_cache = HashMap::new();
        let mut plugin_names = HashMap::new();
        for installed in installed_plugins {
            if !installed.enabled {
                continue;
            }
            let pkg = &installed.package;
            let (pkg_icon_kind, _, pkg_icon_accent) = plugin_visual(pkg);
            let merged = settings_cache
                .get(&pkg.id)
                .cloned()
                .unwrap_or_else(|| plugin_setting_defaults(pkg));
            resolved_cache.insert(pkg.id.clone(), merged);
            plugin_names.insert(pkg.id.clone(), pkg.name.clone());
            for scope in &pkg.scopes {
                if scopes.len() >= MAX_REGISTERED_SCOPES {
                    break;
                }
                let full_id = format!("{}:{}", pkg.id, scope.id);
                let parent_id = scope.parent.as_ref().map(|parent| {
                    if let Some(host_scope) = parent.strip_prefix("host:") {
                        host_scope.to_owned()
                    } else {
                        format!("{}:{}", pkg.id, parent)
                    }
                });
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
                    icon_kind: pkg_icon_kind.clone(),
                    icon_accent: pkg_icon_accent,
                    pinned: scope.pinned,
                    source: ScopeSource::Plugin(pkg.id.clone()),
                    suggest: scope.surfaces.contains(&PluginSurface::Suggest).then(|| {
                        ScopeSuggest {
                            label: scope.suggest_label.clone(),
                            priority: scope.suggest_priority,
                        }
                    }),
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
            } else if scope.parent_id.is_none()
                && let Some(&pinned) = settings.pinned_scopes.get(&scope.id)
            {
                // Ignore stale pinned overrides for child scopes so sub-scopes never leak to the primary bar.
                scope.pinned = pinned;
            }
            if let Some(custom_keywords) = settings.scope_keyword_overrides.get(&scope.id) {
                scope.keywords = custom_keywords.clone();
            }
        }

        // Apply custom tab ordering for top-level scopes while keeping "all" pinned at index 0.
        if !settings.scope_order.is_empty() {
            let mut all_scopes_head = Vec::new();
            let mut primary_rest = Vec::new();
            let mut children = Vec::new();
            for scope in scopes {
                if scope.id == "all" {
                    all_scopes_head.push(scope);
                } else if scope.parent_id.is_none() {
                    primary_rest.push(scope);
                } else {
                    children.push(scope);
                }
            }
            let order = &settings.scope_order;
            primary_rest.sort_by_key(|scope| {
                order
                    .iter()
                    .position(|id| id == &scope.id)
                    .unwrap_or(usize::MAX)
            });
            all_scopes_head.extend(primary_rest);
            all_scopes_head.extend(children);
            scopes = all_scopes_head;
        }

        let mut index_by_id = HashMap::with_capacity(scopes.len());
        for (idx, scope) in scopes.iter().enumerate() {
            index_by_id.insert(scope.id.clone(), idx);
        }

        Self {
            scopes,
            index_by_id,
            plugin_settings_cache: resolved_cache,
            plugin_names,
        }
    }

    pub fn suggest_candidates(&self) -> Vec<crate::source_hints::SuggestScopeCandidate> {
        self.scopes
            .iter()
            .filter_map(|scope| {
                let suggest = scope.suggest.as_ref()?;
                let ScopeProvider::PluginScoped { plugin_id, .. } = &scope.provider else {
                    return None;
                };
                Some(crate::source_hints::SuggestScopeCandidate {
                    plugin_id: plugin_id.clone(),
                    plugin_name: self
                        .plugin_names
                        .get(plugin_id)
                        .cloned()
                        .unwrap_or_else(|| plugin_id.clone()),
                    scope_id: scope.id.clone(),
                    scope_label: scope.label.clone(),
                    suggest_label: suggest.label.clone(),
                    priority: suggest.priority,
                })
            })
            .collect()
    }

    pub fn keyword_conflicts(&self) -> Vec<KeywordConflict> {
        let mut branches: HashMap<String, (String, Vec<String>)> = HashMap::new();
        for scope in self.scopes.iter().filter(|scope| scope.id != "all") {
            let branch_id = self
                .active_ancestor_id(&scope.id)
                .unwrap_or(scope.id.as_str())
                .to_owned();
            let branch_label = self
                .get(&branch_id)
                .map_or_else(|| scope.label.clone(), |branch| branch.label.clone());
            let (_, keywords) = branches
                .entry(branch_id)
                .or_insert_with(|| (branch_label, Vec::new()));
            for keyword in &scope.keywords {
                let normalized = keyword.trim().to_lowercase();
                if !normalized.is_empty() && !keywords.contains(&normalized) {
                    keywords.push(normalized);
                }
            }
        }

        let mut entries = branches
            .into_iter()
            .map(|(id, (label, keywords))| (id, label, keywords))
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
        detect_keyword_conflicts(
            entries
                .iter()
                .map(|(_, label, keywords)| (label.as_str(), keywords.as_slice())),
        )
    }

    pub fn keyword_conflicts_summary(&self) -> String {
        self.keyword_conflicts()
            .into_iter()
            .take(5)
            .map(|c| format!("「{}」({})", c.keyword, c.owners.join(" / ")))
            .collect::<Vec<_>>()
            .join("；")
    }

    #[allow(dead_code)]
    pub fn all_scopes(&self) -> &[ScopeDescriptor] {
        &self.scopes
    }

    pub fn configurable_primary_scopes(&self) -> Vec<&ScopeDescriptor> {
        self.scopes
            .iter()
            .filter(|s| s.parent_id.is_none() && s.id != "all")
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<&ScopeDescriptor> {
        self.index_by_id.get(id).map(|&idx| &self.scopes[idx])
    }

    pub fn contains(&self, id: &str) -> bool {
        self.index_by_id.contains_key(id)
    }

    pub fn normalize_scope_id(&self, id: &str) -> String {
        let mapped = match id {
            "folders" => "files:folders",
            "content" => "files:content",
            "windows" | "processes" | "settings" | "pipit_settings" => "system",
            "commands" | "devtools" => "tools",
            other => other,
        };
        if self.contains(mapped) {
            mapped.to_owned()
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
        let mut current = self.get(active_scope_id)?;
        for _ in 0..8 {
            let Some(parent_id) = current.parent_id.as_deref() else {
                return Some(current.id.as_str());
            };
            let Some(parent) = self.get(parent_id) else {
                break;
            };
            current = parent;
        }
        Some(current.id.as_str())
    }

    pub fn display_label(&self, scope_id: &str) -> String {
        let Some(scope) = self.get(scope_id) else {
            return String::new();
        };
        let mut labels = vec![scope.label.clone()];
        let mut parent_id = scope.parent_id.as_deref();
        for _ in 0..3 {
            let Some(parent) = parent_id.and_then(|id| self.get(id)) else {
                break;
            };
            labels.push(parent.label.clone());
            parent_id = parent.parent_id.as_deref();
        }
        labels.reverse();
        labels.join(" › ")
    }

    pub fn scope_for_group(&self, group: &str) -> Option<&str> {
        self.scopes
            .iter()
            .filter(|scope| scope.id != "all")
            .filter(|scope| match &scope.provider {
                ScopeProvider::Groups(groups) => groups.contains(&group),
                _ => false,
            })
            .max_by_key(|scope| self.scope_depth(scope))
            .map(|scope| scope.id.as_str())
    }

    fn scope_depth(&self, scope: &ScopeDescriptor) -> usize {
        let mut depth = 0usize;
        let mut parent_id = scope.parent_id.as_deref();
        for _ in 0..8 {
            let Some(parent) = parent_id.and_then(|id| self.get(id)) else {
                break;
            };
            depth += 1;
            parent_id = parent.parent_id.as_deref();
        }
        depth
    }

    #[cfg(test)]
    pub fn primary_chips(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        self.primary_chips_with_overrides(all_results, active_scope_id, &[], false)
    }

    pub fn primary_chips_with_overrides(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
        count_overrides: &[(&str, usize)],
        hide_empty: bool,
    ) -> Vec<SearchScopeChipItem> {
        let active = self.normalize_scope_id(active_scope_id);
        let active_ancestor = self.active_ancestor_id(&active).unwrap_or("all");
        let count_for = |id: &str| {
            count_overrides.iter().find(|(k, _)| *k == id).map_or_else(
                || self.count_for_scope(all_results, id),
                |(_, count)| *count,
            )
        };
        let all_count = count_for("all");
        let total_hits = count_overrides
            .iter()
            .map(|(_, count)| *count)
            .fold(all_count, usize::max);

        // all、已固定（pinned）的 scope、当前激活 scope（含其祖先）以及插件导航
        // scope 始终保留，不受命中数为 0 影响；其它内置 scope 保留 hide-empty
        // 意图：hide_empty 开启时隐藏空项，关闭时照常展示。`all` 是聚合入口，
        // 不参与「非空 scope 数」统计。
        let mut chips = Vec::new();
        let mut non_empty_scopes = 0usize;
        let mut has_pinned_or_plugin_chip = false;
        for scope in &self.scopes {
            if scope.parent_id.is_some() {
                continue;
            }
            let is_all = scope.id == "all";
            let is_active = scope.id == active || scope.id == active_ancestor;
            let is_plugin_nav = matches!(scope.source, ScopeSource::Plugin(_));
            let count = count_for(&scope.id);
            let always_keep = is_all || scope.pinned || is_active || is_plugin_nav;
            if !always_keep && hide_empty && count == 0 {
                continue;
            }
            if !is_all && count > 0 {
                non_empty_scopes += 1;
            }
            if scope.pinned || is_plugin_nav {
                has_pinned_or_plugin_chip = true;
            }
            chips.push(SearchScopeChipItem {
                key: scope.id.clone(),
                label: scope.label.clone(),
                count,
                active: is_active,
            });
        }
        // 只要存在 pinned/plugin 导航 chip，标签条必须显示，不被 <6 的阈值规则隐藏。
        if !has_pinned_or_plugin_chip && !scope_bar_visible(total_hits, non_empty_scopes) {
            return Vec::new();
        }
        // 记住的 active scope 仍非空时保持选中，否则回退到 all（首个非空聚合项），
        // 让调用方与上层视图同步到回退后的 scope 重新查询。
        let active_index = chips
            .iter()
            .position(|chip| chip.active && chip.count > 0)
            .or_else(|| chips.iter().position(|chip| chip.key == "all"))
            .unwrap_or(0);
        for (index, chip) in chips.iter_mut().enumerate() {
            chip.active = index == active_index;
        }
        chips
    }

    #[cfg(test)]
    pub fn sub_scope_chips(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        self.sub_scope_chips_with_overrides(all_results, active_scope_id, &[], false)
    }

    pub fn sub_scope_chips_with_overrides(
        &self,
        all_results: &[SearchResult],
        active_scope_id: &str,
        count_overrides: &[(&str, usize)],
        hide_empty: bool,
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

        if self.get(root_parent_id).is_none() {
            return Vec::new();
        }
        let count_for = |id: &str| {
            count_overrides
                .iter()
                .find(|(k, _)| *k == id)
                .map_or_else(|| self.count_for_scope(all_results, id), |(_, c)| *c)
        };

        let all_count = count_overrides
            .iter()
            .find(|(k, _)| *k == "all")
            .map_or(all_results.len(), |(_, c)| *c);
        let total_hits = count_overrides
            .iter()
            .map(|(_, count)| *count)
            .fold(all_count, usize::max);

        // 插件动态导航子 chip 与当前 active 子 chip 无条件保留；内置子 scope
        // 在 hide_empty 开启时过滤 0 命中项。阈值规则只约束内置子 scope。
        let children: Vec<&ScopeDescriptor> = self
            .children_of(root_parent_id)
            .into_iter()
            .filter(|child| {
                active_scope_id == child.id
                    || matches!(child.source, ScopeSource::Plugin(_))
                    || count_for(&child.id) > 0
                    || !hide_empty
            })
            .collect();
        if children.is_empty() {
            return Vec::new();
        }
        let has_plugin_or_active_child = children.iter().any(|child| {
            active_scope_id == child.id || matches!(child.source, ScopeSource::Plugin(_))
        });
        let non_empty_children = children
            .iter()
            .filter(|child| count_for(&child.id) > 0)
            .count();
        if !has_plugin_or_active_child && !scope_bar_visible(total_hits, non_empty_children) {
            return Vec::new();
        }

        let mut chips = Vec::with_capacity(children.len());
        for child in children {
            chips.push(SearchScopeChipItem {
                key: child.id.clone(),
                label: child.label.clone(),
                count: count_for(&child.id),
                active: active_scope_id == child.id,
            });
        }
        chips
    }

    pub fn cycle_visible_scope(
        &self,
        visible_ids: &[String],
        current_id: &str,
        delta: isize,
    ) -> String {
        if !visible_ids.is_empty() {
            let current_pos = visible_ids
                .iter()
                .position(|k| k == current_id)
                .or_else(|| {
                    self.active_ancestor_id(current_id)
                        .and_then(|ancestor| visible_ids.iter().position(|key| key == ancestor))
                });
            let base = match current_pos {
                Some(pos) => pos as isize,
                None if delta < 0 => 0,
                None => -1,
            };
            let len = visible_ids.len() as isize;
            let next = (base + delta).rem_euclid(len) as usize;
            return visible_ids[next].clone();
        }
        self.cycle_primary_scope(current_id, delta)
    }

    pub fn cycle_primary_scope(&self, current_id: &str, delta: isize) -> String {
        let keys: Vec<&str> = self
            .scopes
            .iter()
            .filter(|s| s.parent_id.is_none() && (s.id == "all" || s.pinned || s.id == current_id))
            .map(|s| s.id.as_str())
            .collect();
        if keys.is_empty() {
            return "all".to_owned();
        }
        let current_key = self.active_ancestor_id(current_id).unwrap_or(current_id);
        let pos = keys.iter().position(|&key| key == current_key).unwrap_or(0) as isize;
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
                let empty = HashMap::new();
                let settings = self.plugin_settings_cache.get(plugin_id).unwrap_or(&empty);
                let result_action =
                    match action_spec {
                        PluginActionSpec::OpenUrl(tpl) => Action::OpenUri(expand_plugin_template(
                            tpl,
                            effective_query,
                            settings,
                            true,
                        )),
                        PluginActionSpec::CopyText(tpl) => Action::CopyText(
                            expand_plugin_template(tpl, effective_query, settings, false),
                        ),
                        PluginActionSpec::FillQuery(tpl) => Action::FillQuery(
                            expand_plugin_template(tpl, effective_query, settings, false),
                        ),
                        PluginActionSpec::OpenPage(page_id) => Action::OpenPluginPage {
                            plugin_id: plugin_id.clone(),
                            page_id: page_id.clone(),
                        },
                        PluginActionSpec::Notify(text) => Action::Notify {
                            title: scope.label.clone(),
                            body: expand_plugin_template(text, effective_query, settings, false),
                        },
                        PluginActionSpec::PluginCommand(command_id) => Action::PluginCommand {
                            plugin_id: plugin_id.clone(),
                            command_id: command_id.clone(),
                            argument: effective_query.to_owned(),
                        },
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
                    secondary_actions: Vec::new(),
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

    fn group_result(id: u64, group: &str) -> SearchResult {
        SearchResult {
            item: LauncherItem {
                id,
                title: format!("item-{id}"),
                subtitle: String::new(),
                description: String::new(),
                group: group.into(),
                icon_text: String::new(),
                icon_kind: "file".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::CopyText(format!("item-{id}")),
            plugin_id: None,
            telemetry_id: None,
            secondary_actions: Vec::new(),
        }
    }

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
            bundled: false,
            bundled_policy: None,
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
        assert_eq!(folders.scope_id, "files");
        assert_eq!(folders.effective_query, "喂养");

        let content = reg.parse_scoped_query("喂养 nr", "all");
        assert_eq!(content.scope_id, "files:content");
        assert_eq!(content.effective_query, "喂养");

        let proc_q = reg.parse_scoped_query("喂养 jc", "all");
        assert_eq!(proc_q.scope_id, "system");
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

        let sub_overrides = [
            ("all", 6usize),
            ("com.example.agent:opencode", 4),
            ("com.example.agent:codex", 2),
        ];
        let parent_subs = reg.sub_scope_chips_with_overrides(
            &[],
            "com.example.agent:agent",
            &sub_overrides,
            true,
        );
        assert_eq!(parent_subs.len(), 2);
        assert_eq!(parent_subs[0].label, "OpenCode");
        assert_eq!(parent_subs[1].label, "Codex");
        assert!(parent_subs.iter().all(|chip| !chip.active));

        let child_subs = reg.sub_scope_chips_with_overrides(
            &[],
            "com.example.agent:opencode",
            &sub_overrides,
            true,
        );
        assert_eq!(child_subs.len(), 2);
        assert!(child_subs[0].active);
        assert!(!child_subs[1].active);

        let primary_unpinned = reg.primary_chips(&[], "all");
        assert!(
            !primary_unpinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );

        // Child scopes never leak onto the primary tab bar, even if stale pinned_scopes contains them.
        let reg_pinned = agent_registry(true);
        let primary_pinned = reg_pinned.primary_chips(&[], "all");
        assert!(
            !primary_pinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );

        // 插件动态导航子 chip 使用静态元数据，0 命中时也必须保留。
        let static_children =
            reg.sub_scope_chips_with_overrides(&[], "com.example.agent:agent", &[], true);
        assert_eq!(static_children.len(), 2);
        assert!(static_children.iter().all(|chip| chip.count == 0));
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
    fn plugin_children_can_attach_to_builtin_primary_tabs() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V3
[plugin]
id = com.example.dev-tools
name = Dev Tools
version = 1.0.0
runtime = native
[scope.encode]
label = 编解码
parent = host:tools
",
        )
        .unwrap();
        let registry = ScopeRegistry::build(
            &[InstalledPlugin {
                package: pkg,
                enabled: true,
                bundled: false,
                bundled_policy: None,
            }],
            &AppSettings::default(),
        );
        let child = registry
            .get("com.example.dev-tools:encode")
            .expect("plugin child scope");
        assert_eq!(child.parent_id.as_deref(), Some("tools"));
        assert!(
            registry
                .children_of("tools")
                .iter()
                .any(|scope| scope.id == "com.example.dev-tools:encode")
        );
        assert!(
            !registry
                .primary_chips(&[], "all")
                .iter()
                .any(|chip| chip.key == "com.example.dev-tools:encode")
        );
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
            bundled: false,
            bundled_policy: None,
        }];
        let reg = ScopeRegistry::build(&installed, &AppSettings::default());
        let results = reg.build_plugin_scope_results("com.example.scope-defaults:convert", "");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].action, Action::FillQuery("base64 ".into()));
    }

    #[test]
    fn system_settings_scope_routes_keywords_and_filters_settings_group() {
        let reg = agent_registry(false);
        assert!(reg.contains("system"));
        assert_eq!(reg.normalize_scope_id("settings"), "system");
        assert_eq!(reg.normalize_scope_id("windows"), "system");
        assert_eq!(reg.normalize_scope_id("processes"), "system");
        assert_eq!(reg.normalize_scope_id("pipit_settings"), "system");
        assert_eq!(reg.normalize_scope_id("folders"), "files:folders");
        assert_eq!(reg.normalize_scope_id("content"), "files:content");

        let prefix = reg.parse_scoped_query("sz 显示", "all");
        assert_eq!(prefix.scope_id, "system");
        assert_eq!(prefix.effective_query, "显示");
        assert!(prefix.inline_triggered);

        let suffix = reg.parse_scoped_query("显示 settings", "all");
        assert_eq!(suffix.scope_id, "system");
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
            secondary_actions: Vec::new(),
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
            secondary_actions: Vec::new(),
        };

        let filtered = reg.filter_results(&[page, web], "system");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].item.group, "系统设置");
    }

    #[test]
    fn software_settings_routes_into_unified_system_scope() {
        let reg = agent_registry(false);
        assert!(!reg.contains("pipit_settings"));
        assert!(!reg.contains("folders"));
        assert!(!reg.contains("content"));
        assert!(!reg.contains("windows"));
        assert!(!reg.contains("processes"));

        let chips = reg.primary_chips_with_overrides(
            &[],
            "all",
            &[
                ("all", 10),
                ("apps", 2),
                ("files", 2),
                ("tools", 2),
                ("clipboard", 2),
                ("system", 2),
                ("web", 2),
            ],
            true,
        );
        let keys = chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            vec![
                "all",
                "apps",
                "files",
                "tools",
                "clipboard",
                "system",
                "web",
                "com.example.agent:agent"
            ]
        );
        assert!(reg.sub_scope_chips(&[], "system").is_empty());

        let prefix = reg.parse_scoped_query("rjsz 剪贴板", "all");
        assert_eq!(prefix.scope_id, "system");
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
            secondary_actions: Vec::new(),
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
            secondary_actions: Vec::new(),
        };
        let filtered = reg.filter_results(&[pipit, app], "system");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].item.group, "Pipit");
    }

    #[test]
    fn primary_chips_with_overrides_preserve_other_tab_counts_and_hide_empty() {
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
            secondary_actions: Vec::new(),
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
            secondary_actions: Vec::new(),
        };
        let tool = SearchResult {
            item: LauncherItem {
                id: 3,
                title: "研发工作台".into(),
                subtitle: "插件 · dev-workbench".into(),
                description: String::new(),
                group: "工具".into(),
                icon_text: String::new(),
                icon_kind: "code".into(),
                accent: 4,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action: Action::CopyText("wb".into()),
            plugin_id: Some("com.pipit.example.dev-workbench".into()),
            telemetry_id: None,
            secondary_actions: Vec::new(),
        };
        let mut base = vec![app, file, tool];
        for index in 0..4u64 {
            let mut extra = group_result(10 + index, "文件");
            extra.item.title = format!("file-{index}.rs");
            base.push(extra);
        }
        let chips = reg.primary_chips_with_overrides(
            &base,
            "tools",
            &[("files", 8), ("clipboard", 2)],
            false,
        );
        let count_of = |key: &str| chips.iter().find(|c| c.key == key).map(|c| c.count);
        assert_eq!(count_of("all"), Some(7));
        assert_eq!(count_of("apps"), Some(1));
        assert_eq!(count_of("files"), Some(8));
        assert_eq!(count_of("tools"), Some(1));
        assert_eq!(count_of("clipboard"), Some(2));
        // pinned 的 scope 即使 0 命中、即使 hide_empty 开启也始终保留。
        assert_eq!(count_of("system"), Some(0));
        assert_eq!(count_of("web"), Some(0));
        assert!(
            chips
                .iter()
                .find(|c| c.key == "tools")
                .is_some_and(|c| c.active)
        );

        let hidden = reg.primary_chips_with_overrides(
            &base,
            "tools",
            &[("files", 8), ("clipboard", 2)],
            true,
        );
        let hidden_keys: Vec<&str> = hidden.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            hidden_keys,
            vec![
                "all",
                "apps",
                "files",
                "tools",
                "clipboard",
                "system",
                "web"
            ]
        );
    }

    #[test]
    fn pinned_scopes_keep_tab_bar_visible_and_active_scope_is_retained() {
        let reg = ScopeRegistry::default();

        // 0 命中：pinned/all 标签仍保留，标签条不被阈值规则清空。
        let chips = reg.primary_chips_with_overrides(&[], "all", &[], true);
        assert_eq!(chips.len(), 7);
        assert!(chips.iter().all(|chip| chip.count == 0));
        assert!(
            chips
                .iter()
                .find(|chip| chip.key == "all")
                .is_some_and(|chip| chip.active)
        );

        // 只有 1 个非空分类：标签条保持可见并保留 active 选中项。
        let apps: Vec<SearchResult> = (0..8).map(|i| group_result(100 + i, "应用")).collect();
        let chips = reg.primary_chips_with_overrides(&apps, "all", &[], true);
        assert_eq!(chips.len(), 7);
        assert_eq!(
            chips
                .iter()
                .find(|chip| chip.key == "apps")
                .map(|chip| chip.count),
            Some(8)
        );

        // 记住的 active scope 即使 0 命中仍保留 chip，但选中态回退到 all。
        let chips = reg.primary_chips_with_overrides(&apps, "web", &[], true);
        let web = chips
            .iter()
            .find(|chip| chip.key == "web")
            .expect("active web chip retained");
        assert_eq!(web.count, 0);
        assert!(!web.active);
        assert!(
            chips
                .iter()
                .find(|chip| chip.key == "all")
                .is_some_and(|chip| chip.active)
        );
        // active 子 scope 有命中时，通过其顶层祖先保持选中。
        let files: Vec<SearchResult> = (0..2).map(|i| group_result(200 + i, "文件")).collect();
        let chips = reg.primary_chips_with_overrides(&files, "files:content", &[], true);
        assert!(
            chips
                .iter()
                .find(|chip| chip.key == "files")
                .is_some_and(|chip| chip.active)
        );

        // 阈值函数本身保留给没有 pinned/plugin 导航 chip 的场景。
        assert!(!scope_bar_visible(SCOPE_TABS_MIN_RESULTS - 1, 2));
        assert!(!scope_bar_visible(SCOPE_TABS_MIN_RESULTS, 1));
        assert!(scope_bar_visible(SCOPE_TABS_MIN_RESULTS, 2));
    }

    #[test]
    fn unpinned_builtin_empty_scope_is_still_hidden() {
        let mut settings = AppSettings::default();
        settings.pinned_scopes.insert("web".into(), false);
        settings.pinned_scopes.insert("system".into(), false);
        let reg = ScopeRegistry::build(&[], &settings);
        let results: Vec<SearchResult> = (0..2).map(|i| group_result(100 + i, "应用")).collect();

        let chips = reg.primary_chips_with_overrides(&results, "all", &[], true);
        let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
        assert!(!keys.contains(&"web"));
        assert!(!keys.contains(&"system"));
        assert!(keys.contains(&"apps"));
        assert!(keys.contains(&"all"));

        // hide_empty 关闭时非 pinned 的空 scope 可展示。
        let shown = reg.primary_chips_with_overrides(&results, "all", &[], false);
        let shown_keys: Vec<&str> = shown.iter().map(|chip| chip.key.as_str()).collect();
        assert!(shown_keys.contains(&"web"));
        assert!(shown_keys.contains(&"system"));
    }

    #[test]
    fn plugin_navigation_scope_kept_when_empty_and_active_falls_back() {
        let reg = agent_registry(false);
        let mut results: Vec<SearchResult> = (0..3).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..3).map(|i| group_result(10 + i, "文件")));

        let chips =
            reg.primary_chips_with_overrides(&results, "com.example.agent:agent", &[], true);
        let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
        assert!(keys.contains(&"all"));
        assert!(keys.contains(&"com.example.agent:agent"));
        let plugin_chip = chips
            .iter()
            .find(|chip| chip.key == "com.example.agent:agent")
            .expect("plugin navigation chip");
        assert_eq!(plugin_chip.count, 0);
        assert!(!plugin_chip.active);
        assert!(
            chips
                .iter()
                .find(|chip| chip.key == "all")
                .is_some_and(|chip| chip.active)
        );

        // 进入插件子 scope 且有命中时，顶层插件导航 tab 通过祖先保持选中。
        let mut plugin_results: Vec<SearchResult> =
            (0..2).map(|i| group_result(100 + i, "插件")).collect();
        for result in &mut plugin_results {
            result.plugin_id = Some("com.example.agent".into());
        }
        let chips = reg.primary_chips_with_overrides(
            &plugin_results,
            "com.example.agent:opencode",
            &[],
            true,
        );
        assert!(
            chips
                .iter()
                .find(|chip| chip.key == "com.example.agent:agent")
                .is_some_and(|chip| chip.active)
        );
    }

    #[test]
    fn sub_scope_chips_keep_plugin_and_active_children_and_threshold_builtin_only() {
        let reg = ScopeRegistry::default();
        let chips = reg.sub_scope_chips_with_overrides(
            &[],
            "files",
            &[
                ("all", 8),
                ("files:names", 5),
                ("files:folders", 0),
                ("files:content", 3),
            ],
            true,
        );
        let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
        assert_eq!(keys, vec!["files:names", "files:content"]);

        let only_one = reg.sub_scope_chips_with_overrides(
            &[],
            "files",
            &[
                ("all", 8),
                ("files:names", 8),
                ("files:folders", 0),
                ("files:content", 0),
            ],
            true,
        );
        assert!(only_one.is_empty());

        // 空的内置 active 子 chip 无条件保留。
        let active = reg.sub_scope_chips_with_overrides(
            &[],
            "files:content",
            &[
                ("all", 0),
                ("files:folders", 0),
                ("files:names", 0),
                ("files:content", 0),
            ],
            true,
        );
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].key, "files:content");
        assert!(active[0].active);

        // 插件动态导航子 chip 不受 hide-empty 与阈值约束。
        let plugin_reg = agent_registry(false);
        let plugin_chips =
            plugin_reg.sub_scope_chips_with_overrides(&[], "com.example.agent:agent", &[], true);
        let plugin_keys: Vec<&str> = plugin_chips.iter().map(|chip| chip.key.as_str()).collect();
        assert_eq!(
            plugin_keys,
            vec!["com.example.agent:opencode", "com.example.agent:codex"]
        );
        assert!(plugin_chips.iter().all(|chip| chip.count == 0));
    }

    fn first_party_agent_and_ide_registry(settings: &AppSettings) -> ScopeRegistry {
        let installed = [
            include_str!("../../../plugins/first-party/agent-sessions/manifest.pipit"),
            include_str!("../../../plugins/first-party/ide-projects/manifest.pipit"),
        ]
        .into_iter()
        .map(|manifest| InstalledPlugin {
            package: parse_package(manifest).expect("valid first-party manifest"),
            enabled: true,
            bundled: true,
            bundled_policy: None,
        })
        .collect::<Vec<_>>();
        ScopeRegistry::build(&installed, settings)
    }

    #[test]
    fn default_registry_with_agent_and_ide_plugins_keeps_pinned_tabs_on_short_queries() {
        let reg = first_party_agent_and_ide_registry(&AppSettings::default());
        let agent = "com.pipit.agent-sessions:agent-sessions";
        let ide = "com.pipit.ide-projects:ide-projects";
        assert!(reg.get(agent).is_some_and(|scope| scope.pinned));
        assert!(reg.get(ide).is_some_and(|scope| scope.pinned));

        // 只有 1-3 条 base 结果的全局查询：旧 f405bdb 会因
        // total_hits < 6 / non_empty < 2 返回空 chip 向量，使 pinned 插件 tab 消失。
        for count in 1..=3u64 {
            let results: Vec<SearchResult> =
                (0..count).map(|i| group_result(i + 1, "应用")).collect();
            let chips = reg.primary_chips_with_overrides(&results, "all", &[], true);
            assert!(!chips.is_empty(), "tab bar hidden for {count} base results");
            for key in [agent, ide] {
                let chip = chips
                    .iter()
                    .find(|chip| chip.key == key)
                    .unwrap_or_else(|| {
                        panic!("missing pinned plugin chip {key} for {count} base results")
                    });
                assert_eq!(chip.count, 0);
            }
            assert!(
                chips
                    .iter()
                    .find(|chip| chip.key == "all")
                    .is_some_and(|chip| chip.active)
            );
        }

        // 插件二级导航子 chip 也不能因为 0 命中而被过滤。
        let results: Vec<SearchResult> = (0..2).map(|i| group_result(20 + i, "应用")).collect();
        let agent_subs = reg.sub_scope_chips_with_overrides(&results, agent, &[], true);
        let agent_sub_keys: Vec<&str> = agent_subs.iter().map(|chip| chip.key.as_str()).collect();
        assert_eq!(
            agent_sub_keys,
            vec![
                "com.pipit.agent-sessions:codex",
                "com.pipit.agent-sessions:claude",
                "com.pipit.agent-sessions:opencode"
            ]
        );
        let ide_subs = reg.sub_scope_chips_with_overrides(&results, ide, &[], true);
        let ide_sub_keys: Vec<&str> = ide_subs.iter().map(|chip| chip.key.as_str()).collect();
        assert_eq!(
            ide_sub_keys,
            vec![
                "com.pipit.ide-projects:vscode",
                "com.pipit.ide-projects:idea",
                "com.pipit.ide-projects:jetbrains",
                "com.pipit.ide-projects:zed",
                "com.pipit.ide-projects:sublime"
            ]
        );

        // 非 pinned 的纯内置空 scope 仍隐藏。
        let mut settings = AppSettings::default();
        settings.pinned_scopes.insert("web".into(), false);
        settings.pinned_scopes.insert("system".into(), false);
        let reg = first_party_agent_and_ide_registry(&settings);
        let chips = reg.primary_chips_with_overrides(&results, "all", &[], true);
        let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
        assert!(keys.contains(&agent));
        assert!(keys.contains(&ide));
        assert!(!keys.contains(&"web"));
        assert!(!keys.contains(&"system"));
    }

    #[test]
    fn scope_order_sorts_primary_scopes_and_keeps_all_first() {
        let mut settings = AppSettings::default();
        settings.scope_order = vec!["system".to_owned(), "files".to_owned(), "apps".to_owned()];
        let reg = ScopeRegistry::build(&[], &settings);
        let keys: Vec<&str> = reg
            .configurable_primary_scopes()
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(
            keys,
            vec!["system", "files", "apps", "tools", "clipboard", "web"]
        );
        let chips = reg.primary_chips_with_overrides(
            &[],
            "all",
            &[
                ("all", 12),
                ("apps", 3),
                ("files", 3),
                ("tools", 2),
                ("clipboard", 2),
                ("system", 1),
                ("web", 1),
            ],
            true,
        );
        assert_eq!(chips[0].key, "all");
        assert_eq!(chips[1].key, "system");
        assert_eq!(chips[2].key, "files");
        assert_eq!(chips[3].key, "apps");
    }

    #[test]
    fn default_scope_keywords_do_not_report_parent_child_false_conflicts() {
        let reg = ScopeRegistry::default();
        assert!(
            reg.keyword_conflicts().is_empty(),
            "parent and child scopes intentionally share one branch: {:?}",
            reg.keyword_conflicts()
        );

        let content = reg.parse_scoped_query("内容 配置", "all");
        assert_eq!(content.scope_id, "files:content");
        assert_eq!(content.effective_query, "配置");
        let shorthand = reg.parse_scoped_query("nr 配置", "all");
        assert_eq!(shorthand.scope_id, "files:content");
    }

    #[test]
    fn scope_keyword_overrides_and_conflict_detection_work() {
        let mut settings = AppSettings::default();
        settings.scope_keyword_overrides.insert(
            "apps".to_owned(),
            vec!["wj".to_owned(), "myapps".to_owned()],
        );
        let reg = ScopeRegistry::build(&[], &settings);
        assert_eq!(reg.get("apps").unwrap().keywords, vec!["wj", "myapps"]);
        let conflicts = reg.keyword_conflicts();
        assert!(
            conflicts.iter().any(|c| c.keyword == "wj"),
            "overriding `apps` with `wj` should report a conflict with `files`"
        );
        assert!(reg.keyword_conflicts_summary().contains("wj"));
    }

    #[test]
    fn visible_scope_cycle_wraps_and_resolves_parent_scope() {
        let reg = ScopeRegistry::build(&[], &AppSettings::default());
        let sub_overrides = [
            ("all", 9usize),
            ("files:folders", 3),
            ("files:names", 3),
            ("files:content", 3),
        ];
        let files_children: Vec<String> = reg
            .sub_scope_chips_with_overrides(&[], "files", &sub_overrides, true)
            .into_iter()
            .map(|chip| chip.key)
            .collect();
        assert_eq!(
            reg.cycle_visible_scope(&files_children, "files:names", 1),
            "files:content"
        );
        assert_eq!(
            reg.cycle_visible_scope(&files_children, "files:names", -1),
            "files:folders"
        );
        assert_eq!(
            reg.cycle_visible_scope(&files_children, "files", 1),
            "files:folders"
        );
        assert_eq!(
            reg.cycle_visible_scope(&files_children, "files:content", 1),
            "files:folders"
        );
        assert_eq!(
            reg.cycle_visible_scope(&files_children, "files", -1),
            "files:content"
        );
    }

    #[test]
    fn file_children_have_clear_breadcrumbs_and_group_routes() {
        let reg = ScopeRegistry::build(&[], &AppSettings::default());
        let chips = reg.sub_scope_chips_with_overrides(
            &[],
            "files",
            &[
                ("all", 9usize),
                ("files:folders", 3),
                ("files:names", 3),
                ("files:content", 3),
            ],
            true,
        );
        let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
        assert_eq!(keys, vec!["files:folders", "files:names", "files:content"]);
        let labels: Vec<&str> = chips.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(labels, vec!["文件夹", "名称", "内容"]);

        assert_eq!(reg.display_label("files"), "文件");
        assert_eq!(reg.display_label("files:folders"), "文件 › 文件夹");
        assert_eq!(reg.display_label("files:names"), "文件 › 名称");
        assert_eq!(reg.display_label("files:content"), "文件 › 内容");

        assert_eq!(reg.scope_for_group("文件夹"), Some("files:folders"));
        assert_eq!(reg.scope_for_group("文件"), Some("files:names"));
        assert_eq!(reg.scope_for_group("路径"), Some("files:names"));
        assert_eq!(reg.scope_for_group("文件内容"), Some("files:content"));
    }

    fn v5_translate_installed() -> InstalledPlugin {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V5
[plugin]
id = com.example.translate
name = 翻译
version = 1.0.0
runtime = native
[setting.api_key]
label = AppKey
type = secret
secret = true
required = true
[scope.translate]
label = 翻译
keywords = fy, translate
surfaces = suggest
suggest_label = 翻译 “{query}”
suggest_priority = 80
",
        )
        .unwrap();
        InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }
    }

    #[test]
    fn v5_scope_suggest_metadata_enters_descriptor_and_candidates() {
        let installed = v5_translate_installed();
        let reg = ScopeRegistry::build(&[installed], &AppSettings::default());
        let scope = reg
            .get("com.example.translate:translate")
            .expect("v5 plugin scope registered");
        assert_eq!(
            scope.suggest,
            Some(ScopeSuggest {
                label: Some("翻译 “{query}”".to_owned()),
                priority: 80,
            })
        );
        let candidates = reg.suggest_candidates();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].plugin_id, "com.example.translate");
        assert_eq!(candidates[0].plugin_name, "翻译");
        assert_eq!(candidates[0].scope_id, "com.example.translate:translate");
        assert_eq!(candidates[0].scope_label, "翻译");
        assert_eq!(
            candidates[0].suggest_label.as_deref(),
            Some("翻译 “{query}”")
        );
        assert_eq!(candidates[0].priority, 80);
    }

    #[test]
    fn v4_command_surfaces_do_not_produce_suggest_candidates() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V4
[plugin]
id = com.example.legacy
name = Legacy
version = 1.0.0
runtime = native
[command.send]
title = Send
surfaces = suggest
action = copy_text
value = hi
[scope.find]
label = Find
",
        )
        .unwrap();
        let reg = ScopeRegistry::build(
            &[InstalledPlugin {
                package: pkg,
                enabled: true,
                bundled: false,
                bundled_policy: None,
            }],
            &AppSettings::default(),
        );
        assert!(
            reg.get("com.example.legacy:find")
                .unwrap()
                .suggest
                .is_none()
        );
        assert!(reg.suggest_candidates().is_empty());
    }

    #[test]
    fn disabled_v5_plugin_is_excluded_from_suggest_candidates() {
        let mut installed = v5_translate_installed();
        installed.enabled = false;
        let reg = ScopeRegistry::build(&[installed], &AppSettings::default());
        assert!(!reg.contains("com.example.translate:translate"));
        assert!(reg.suggest_candidates().is_empty());
    }

    #[test]
    fn v5_parent_and_child_suggest_scopes_all_enter_candidates() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V5
[plugin]
id = com.example.multi
name = 多入口
version = 1.0.0
runtime = native
[scope.parent]
label = 父入口
surfaces = suggest
suggest_label = 父 “{query}”
suggest_priority = 70
[scope.child_a]
label = 子入口 A
parent = parent
surfaces = suggest
suggest_priority = 90
[scope.child_b]
label = 子入口 B
parent = parent
surfaces = suggest
suggest_label = 子B {query}
",
        )
        .unwrap();
        let reg = ScopeRegistry::build(
            &[InstalledPlugin {
                package: pkg,
                enabled: true,
                bundled: false,
                bundled_policy: None,
            }],
            &AppSettings::default(),
        );
        let mut candidates = reg.suggest_candidates();
        candidates.sort_by(|left, right| left.scope_id.cmp(&right.scope_id));
        assert_eq!(candidates.len(), 3);
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.plugin_id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "com.example.multi",
                "com.example.multi",
                "com.example.multi"
            ]
        );
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.plugin_name.as_str())
                .collect::<Vec<_>>(),
            vec!["多入口", "多入口", "多入口"]
        );
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.scope_id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "com.example.multi:child_a",
                "com.example.multi:child_b",
                "com.example.multi:parent",
            ]
        );
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.scope_label.as_str())
                .collect::<Vec<_>>(),
            vec!["子入口 A", "子入口 B", "父入口"]
        );
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.priority)
                .collect::<Vec<_>>(),
            vec![90, 50, 70]
        );
        assert_eq!(candidates[0].suggest_label, None);
        assert_eq!(candidates[1].suggest_label.as_deref(), Some("子B {query}"));
        assert_eq!(candidates[2].suggest_label.as_deref(), Some("父 “{query}”"));
        let child = reg
            .get("com.example.multi:child_a")
            .expect("child scope registered");
        assert_eq!(child.parent_id.as_deref(), Some("com.example.multi:parent"));
    }
}
