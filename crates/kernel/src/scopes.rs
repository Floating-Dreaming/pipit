use std::collections::{HashMap, HashSet};

use pipit_protocol::{LauncherItem, SearchScopeChipItem};

use crate::commands::{Action, SearchResult};
use crate::plugin_packages::{
    InstalledPlugin, KeywordConflict, PluginActionSpec, PluginRuntime, PluginSettingsCache,
    PluginSurface, detect_keyword_conflicts, expand_plugin_template, plugin_setting_defaults,
    plugin_visual,
};
use crate::settings::AppSettings;

pub const DEFAULT_PLACEHOLDER: &str = "搜索应用、文件、文件夹或命令…";
pub const MAX_REGISTERED_SCOPES: usize = 128;

/// K7″: strips the clipboard keyword family from a query typed inside the
/// locked 剪贴板 scope so it never turns into a filter term:
/// - `剪贴板` / `clip` alone → empty (direct history listing)
/// - `剪贴板 发票` / `clip 发票` (separated leading or trailing token) → `发票`
/// - `剪贴板发票` / `clip发票` (concatenated) → `发票`; ASCII keywords require a
///   non-alphanumeric boundary so `clipper` is not treated as `clip`
fn strip_clipboard_scope_keyword(trimmed: &str) -> String {
    if trimmed.is_empty() || crate::commands::is_clipboard_keyword(trimmed) {
        return String::new();
    }
    let tokens: Vec<(usize, usize, &str)> = token_spans(trimmed);
    if tokens.len() >= 2 {
        if crate::commands::is_clipboard_keyword(tokens[0].2) {
            return trimmed[tokens[1].0..].trim().to_owned();
        }
        let last = tokens[tokens.len() - 1];
        if crate::commands::is_clipboard_keyword(last.2) {
            let prev_end = tokens[tokens.len() - 2].1;
            return trimmed[..prev_end].trim().to_owned();
        }
    }
    let lower = trimmed.to_lowercase();
    for kw in ["clipboard", "jqb", "jtb", "clip"] {
        if lower.starts_with(kw) {
            let rest = trimmed[kw.len()..].trim();
            let boundary_ok = rest
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if boundary_ok && !rest.is_empty() {
                return rest.to_owned();
            }
        }
    }
    for kw in ["剪贴板", "剪切板", "剪切"] {
        if let Some(rest) = trimmed.strip_prefix(kw) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return rest.to_owned();
            }
        }
    }
    trimmed.to_owned()
}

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
    declarative_plugins: HashSet<String>,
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
                keywords: vec_owned(&[
                    "clip",
                    "clipboard",
                    "jqb",
                    "jtb",
                    "剪贴板",
                    "剪切板",
                    "剪切",
                ]),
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
        let mut declarative_plugins = HashSet::new();
        for installed in installed_plugins {
            if !installed.enabled {
                continue;
            }
            let pkg = &installed.package;
            if pkg.runtime == PluginRuntime::Declarative {
                declarative_plugins.insert(pkg.id.clone());
            }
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
            declarative_plugins,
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
        self.canonical_scope_id(id)
            .unwrap_or_else(|| "all".to_owned())
    }

    fn canonical_scope_id(&self, id: &str) -> Option<String> {
        let mapped = match id {
            "folders" => "files:folders",
            "content" => "files:content",
            "windows" | "processes" | "settings" | "pipit_settings" => "system",
            "commands" | "devtools" => "tools",
            other => other,
        };
        self.contains(mapped).then(|| mapped.to_owned())
    }

    /// A scope is a navigation candidate when its owning built-in plugin is
    /// enabled/available (`clipboard`, `files`, `web`) or it belongs to an
    /// enabled non-declarative plugin.
    fn scope_available(&self, scope: &ScopeDescriptor, settings: &AppSettings) -> bool {
        match &scope.source {
            ScopeSource::Plugin(plugin_id) => !self.declarative_plugins.contains(plugin_id),
            ScopeSource::Core | ScopeSource::BuiltinExtension => {
                let builtin_id = self
                    .active_ancestor_id(&scope.id)
                    .unwrap_or(scope.id.as_str());
                match builtin_id {
                    "clipboard" => settings.plugins.clipboard,
                    "files" => settings.plugins.files,
                    "web" => settings.plugins.web_search,
                    _ => true,
                }
            }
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
        let tokens: Vec<(usize, usize, &str)> = token_spans(trimmed);
        if locked != "all" {
            // K7″: only the 剪贴板 scope treats its own keyword family as scope
            // syntax while locked; every other locked scope keeps the query
            // verbatim (「文件」 inside the 文件 tab still filters by that word).
            let effective = if locked == "clipboard" {
                strip_clipboard_scope_keyword(trimmed)
            } else {
                trimmed.to_owned()
            };
            return ResolvedQuery {
                scope_id: locked,
                effective_query: effective,
                inline_triggered: false,
            };
        }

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
        settings: &AppSettings,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        self.primary_chips_with_overrides(settings, all_results, active_scope_id, &[], false)
    }

    pub fn primary_chips_with_overrides(
        &self,
        settings: &AppSettings,
        all_results: &[SearchResult],
        active_scope_id: &str,
        count_overrides: &[(&str, usize)],
        query_blank: bool,
    ) -> Vec<SearchScopeChipItem> {
        ScopeView::compute(
            self,
            settings,
            all_results,
            count_overrides,
            active_scope_id,
            query_blank,
        )
        .primary
    }

    #[cfg(test)]
    pub fn sub_scope_chips(
        &self,
        settings: &AppSettings,
        all_results: &[SearchResult],
        active_scope_id: &str,
    ) -> Vec<SearchScopeChipItem> {
        self.sub_scope_chips_with_overrides(settings, all_results, active_scope_id, &[], false)
    }

    pub fn sub_scope_chips_with_overrides(
        &self,
        settings: &AppSettings,
        all_results: &[SearchResult],
        active_scope_id: &str,
        count_overrides: &[(&str, usize)],
        query_blank: bool,
    ) -> Vec<SearchScopeChipItem> {
        ScopeView::compute(
            self,
            settings,
            all_results,
            count_overrides,
            active_scope_id,
            query_blank,
        )
        .sub
    }

    /// Cycles through a visible scope ring (K4): keys wrap around, a current id
    /// that is not in the ring lands on the first key for `delta > 0` and the
    /// last key for `delta < 0`, and rings of length <= 1 are a no-op.
    pub fn cycle_visible_scope(
        &self,
        visible_ids: &[String],
        current_id: &str,
        delta: isize,
    ) -> String {
        if visible_ids.len() <= 1 || delta == 0 {
            return current_id.to_owned();
        }
        let current_pos = visible_ids
            .iter()
            .position(|key| key == current_id)
            .or_else(|| {
                self.active_ancestor_id(current_id)
                    .and_then(|ancestor| visible_ids.iter().position(|key| key == ancestor))
            });
        match current_pos {
            Some(pos) => {
                let len = visible_ids.len() as isize;
                let next = (pos as isize + delta).rem_euclid(len) as usize;
                visible_ids[next].clone()
            }
            None if delta > 0 => visible_ids[0].clone(),
            None => visible_ids[visible_ids.len() - 1].clone(),
        }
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

    /// Ids of every registered scope, in configuration order (K2⁗ count source).
    pub fn scope_ids(&self) -> Vec<String> {
        self.scopes.iter().map(|scope| scope.id.clone()).collect()
    }

    /// Single scope-membership predicate shared by display (`filter_results`)
    /// and chip counting (K2⁗) so a chip's count equals the rows it shows.
    pub fn result_matches_scope(&self, scope_id: &str, result: &SearchResult) -> bool {
        let Some(scope) = self.get(scope_id) else {
            return true;
        };
        match &scope.provider {
            ScopeProvider::All => true,
            ScopeProvider::Groups(groups) => groups.contains(&result.item.group.as_str()),
            ScopeProvider::PluginScoped { plugin_id, .. } => {
                result.plugin_id.as_deref() == Some(plugin_id.as_str())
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

pub type ScopeChip = SearchScopeChipItem;

/// Single source of truth for visible scope tabs, active flags and the
/// active-scope fallback target (contract K1–K3).
///
/// `active` flags are derived only from the active scope passed in (no
/// hit-count based rewrite). When that scope is unavailable it is reported
/// through `active_changed` / `fell_back_from` / `active_scope_id` instead of
/// silently switching tabs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScopeView {
    pub primary: Vec<ScopeChip>,
    pub sub: Vec<ScopeChip>,
    pub active_primary: String,
    /// Active scope after visibility fallback (K3′); caller writes this back.
    pub active_scope_id: String,
    pub active_changed: bool,
    pub fell_back_from: Option<String>,
}

struct ScopePass {
    primary: Vec<ScopeChip>,
    sub: Vec<ScopeChip>,
    active_primary: String,
}

impl ScopeView {
    pub fn compute(
        registry: &ScopeRegistry,
        settings: &AppSettings,
        all_results: &[SearchResult],
        count_overrides: &[(&str, usize)],
        active_scope_id: &str,
        query_blank: bool,
    ) -> Self {
        let canonical = registry.canonical_scope_id(active_scope_id);
        let mut active = canonical.clone().unwrap_or_else(|| "all".to_owned());
        let mut fell_back_from =
            (canonical.is_none() && active_scope_id != "all").then(|| active_scope_id.to_owned());
        let mut active_changed = fell_back_from.is_some();
        let mut pass = compute_scope_pass(
            registry,
            settings,
            all_results,
            count_overrides,
            &active,
            query_blank,
        );
        // K2‴/K3′: only an unavailable scope falls back. A bar hidden by the
        // display gate (or a sub bar hidden by its gate) keeps the active
        // scope — label, placeholder and Esc-to-all stay untouched.
        let active_available = registry
            .get(&active)
            .is_some_and(|scope| registry.scope_available(scope, settings));
        if !active_available {
            let fallback = scope_fallback_target(registry, settings, &active);
            if fallback != active {
                if fell_back_from.is_none() {
                    fell_back_from = Some(active.clone());
                }
                active = fallback;
                active_changed = true;
                pass = compute_scope_pass(
                    registry,
                    settings,
                    all_results,
                    count_overrides,
                    &active,
                    query_blank,
                );
            }
        }
        ScopeView {
            primary: pass.primary,
            sub: pass.sub,
            active_primary: pass.active_primary,
            active_scope_id: active,
            active_changed,
            fell_back_from,
        }
    }

    /// Key sequence of the visible primary tabs (the K4 Tab ring).
    pub fn primary_keys(&self) -> Vec<String> {
        self.primary.iter().map(|chip| chip.key.clone()).collect()
    }

    /// Cycles the primary ring from `current_scope_id` (contract K4).
    pub fn cycle_primary(
        &self,
        registry: &ScopeRegistry,
        current_scope_id: &str,
        delta: isize,
    ) -> String {
        registry.cycle_visible_scope(&self.primary_keys(), current_scope_id, delta)
    }
}

fn compute_scope_pass(
    registry: &ScopeRegistry,
    settings: &AppSettings,
    all_results: &[SearchResult],
    count_overrides: &[(&str, usize)],
    active: &str,
    _query_blank: bool,
) -> ScopePass {
    let count_for = |id: &str| {
        count_overrides.iter().find(|(k, _)| *k == id).map_or_else(
            || registry.count_for_scope(all_results, id),
            |(_, count)| *count,
        )
    };
    let active_primary = registry
        .active_ancestor_id(active)
        .unwrap_or("all")
        .to_owned();

    // 候选集：all + 已启用且可用内置 scope + 已启用非 declarative 插件顶层 scope。
    // 顶栏是「进入按需搜索」的入口：即使某个来源默认不参与全部搜索、当前
    // 查询也没有命中，仍保留其 Tab（无命中时不显示数量），否则深度来源
    // 在全局搜索里没有任何可点击入口。
    let primary_candidates: Vec<&ScopeDescriptor> = registry
        .scopes
        .iter()
        .filter(|scope| scope.parent_id.is_none() && registry.scope_available(scope, settings))
        .collect();
    let mut primary = Vec::with_capacity(primary_candidates.len());
    for scope in primary_candidates {
        let count = count_for(&scope.id);
        let is_active = scope.id == active || scope.id == active_primary;
        primary.push(SearchScopeChipItem {
            key: scope.id.clone(),
            label: scope.label.clone(),
            count,
            active: is_active,
            empty: count == 0,
        });
    }

    // 二级候选 = active 一级的全部可用子 scope，同样作为「进入后按需查询」
    // 的静态入口展示（如 Agent 会话下的 Codex / Claude / OpenCode）。
    let mut sub = Vec::new();
    if active_primary != "all" {
        for child in registry
            .children_of(&active_primary)
            .into_iter()
            .filter(|child| registry.scope_available(child, settings))
        {
            let count = count_for(&child.id);
            sub.push(SearchScopeChipItem {
                key: child.id.clone(),
                label: child.label.clone(),
                count,
                active: child.id == active,
                empty: count == 0,
            });
        }
    }

    ScopePass {
        primary,
        sub,
        active_primary,
    }
}

fn scope_fallback_target(registry: &ScopeRegistry, settings: &AppSettings, active: &str) -> String {
    if let Some(scope) = registry.get(active)
        && scope.parent_id.is_some()
        && let Some(parent) = registry.active_ancestor_id(active)
        && registry
            .get(parent)
            .is_some_and(|scope| registry.scope_available(scope, settings))
    {
        return parent.to_owned();
    }
    "all".to_owned()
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
runtime = native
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

    fn keys_of(chips: &[SearchScopeChipItem]) -> Vec<&str> {
        chips.iter().map(|chip| chip.key.as_str()).collect()
    }

    fn chip_of<'a>(chips: &'a [SearchScopeChipItem], key: &str) -> Option<&'a SearchScopeChipItem> {
        chips.iter().find(|chip| chip.key == key)
    }

    fn settings_with_clipboard() -> AppSettings {
        let mut settings = AppSettings::default();
        settings.plugins.clipboard = true;
        settings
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
    fn clipboard_keyword_family_routes_like_clip_including_clipboard_and_jianqie() {
        let reg = ScopeRegistry::default();
        for (query, effective) in [
            ("clip 发票", "发票"),
            ("clipboard 发票", "发票"),
            ("剪切 发票", "发票"),
            ("剪贴板 发票", "发票"),
            ("剪切板 发票", "发票"),
            ("jqb 发票", "发票"),
            ("jtb 发票", "发票"),
        ] {
            let resolved = reg.parse_scoped_query(query, "all");
            assert_eq!(resolved.scope_id, "clipboard", "{query}");
            assert_eq!(resolved.effective_query, effective, "{query}");
            assert!(resolved.inline_triggered, "{query}");
        }
        let trailing = reg.parse_scoped_query("发票 clipboard", "all");
        assert_eq!(trailing.scope_id, "clipboard");
        assert_eq!(trailing.effective_query, "发票");

        // Locked clipboard scope: its own keyword is stripped, never a filter.
        for keyword in ["clip", "clipboard", "剪切", "剪贴板"] {
            let locked = reg.parse_scoped_query(keyword, "clipboard");
            assert_eq!(locked.scope_id, "clipboard");
            assert!(locked.effective_query.is_empty(), "{keyword}");
            let filtered = reg.parse_scoped_query(&format!("{keyword} 发票"), "clipboard");
            assert_eq!(filtered.scope_id, "clipboard");
            assert_eq!(filtered.effective_query, "发票", "{keyword}");
        }
    }

    #[test]
    fn builds_two_level_sub_scope_chips_and_pinning() {
        let reg = agent_registry(false);
        let settings = AppSettings::default();
        assert!(reg.sub_scope_chips(&settings, &[], "apps").is_empty());

        // K2‴ gate: two hit categories and >= 10 total hits keep the bar.
        let mut results: Vec<SearchResult> = (0..6).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..6).map(|i| group_result(20 + i, "文件")));
        let sub_overrides = [
            ("com.example.agent:opencode", 4usize),
            ("com.example.agent:codex", 2),
        ];
        let parent_subs = reg.sub_scope_chips_with_overrides(
            &settings,
            &results,
            "com.example.agent:agent",
            &sub_overrides,
            false,
        );
        assert_eq!(parent_subs.len(), 2);
        assert_eq!(parent_subs[0].label, "OpenCode");
        assert_eq!(parent_subs[1].label, "Codex");
        assert!(parent_subs.iter().all(|chip| !chip.active));

        let child_subs = reg.sub_scope_chips_with_overrides(
            &settings,
            &results,
            "com.example.agent:opencode",
            &sub_overrides,
            false,
        );
        assert_eq!(child_subs.len(), 2);
        assert!(child_subs[0].active);
        assert!(!child_subs[1].active);

        // Child scopes never leak onto the primary tab bar, even with stale pin overrides.
        let primary_unpinned = reg.primary_chips(&settings, &[], "all");
        assert!(
            !primary_unpinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );
        let reg_pinned = agent_registry(true);
        let primary_pinned = reg_pinned.primary_chips(&settings, &[], "all");
        assert!(
            !primary_pinned
                .iter()
                .any(|c| c.key == "com.example.agent:opencode")
        );

        // Sub scopes are static entry tabs: every available child stays visible
        // even with zero hits, with `empty` marking the hit-less chips.
        let one_child = [("com.example.agent:opencode", 4usize)];
        let with_one = reg.sub_scope_chips_with_overrides(
            &settings,
            &results,
            "com.example.agent:agent",
            &one_child,
            false,
        );
        assert_eq!(with_one.len(), 2);
        assert_eq!(with_one[0].count, 4);
        assert!(!with_one[0].empty);
        assert_eq!(with_one[1].count, 0);
        assert!(with_one[1].empty);

        let no_hits = reg.sub_scope_chips_with_overrides(
            &settings,
            &results,
            "com.example.agent:agent",
            &[],
            false,
        );
        assert_eq!(no_hits.len(), 2);
        assert!(no_hits.iter().all(|chip| chip.empty && chip.count == 0));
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
                .primary_chips(&AppSettings::default(), &[], "all")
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

        let settings = settings_with_clipboard();
        let chips = reg.primary_chips_with_overrides(
            &settings,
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
                ("com.example.agent:agent", 1),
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
        assert!(reg.sub_scope_chips(&settings, &[], "system").is_empty());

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
        let app = group_result(1, "应用");
        let mut file = group_result(2, "文件");
        file.item.title = "code.rs".into();
        let mut tool = group_result(3, "工具");
        tool.item.title = "研发工作台".into();
        tool.plugin_id = Some("com.pipit.example.dev-workbench".into());
        let mut base = vec![app, file, tool];
        for index in 0..4u64 {
            let mut extra = group_result(10 + index, "文件");
            extra.item.title = format!("file-{index}.rs");
            base.push(extra);
        }
        let settings = settings_with_clipboard();
        let overrides = [("all", 12), ("files", 8), ("clipboard", 2)];
        let chips = reg.primary_chips_with_overrides(&settings, &base, "tools", &overrides, false);
        let count_of = |key: &str| chips.iter().find(|c| c.key == key).map(|c| c.count);
        assert_eq!(count_of("all"), Some(12));
        assert_eq!(count_of("apps"), Some(1));
        assert_eq!(count_of("files"), Some(8));
        assert_eq!(count_of("tools"), Some(1));
        assert_eq!(count_of("clipboard"), Some(2));
        assert_eq!(count_of("system"), Some(0));
        assert_eq!(count_of("web"), Some(0));
        assert!(
            chips
                .iter()
                .all(|chip| chip.active == (chip.key == "tools"))
        );
        assert!(
            chips
                .iter()
                .filter(|chip| chip.count == 0)
                .all(|chip| chip.empty)
        );

        // Legacy hide_empty_tabs/threshold settings no longer hide entry tabs.
        let mut shown_settings = settings.clone();
        shown_settings.hide_empty_tabs = false;
        let shown =
            reg.primary_chips_with_overrides(&shown_settings, &base, "tools", &overrides, false);
        assert_eq!(keys_of(&shown), keys_of(&chips));
        let low_overrides = [("all", 9), ("files", 8), ("clipboard", 1)];
        let low = reg.primary_chips_with_overrides(
            &shown_settings,
            &base,
            "tools",
            &low_overrides,
            false,
        );
        assert_eq!(keys_of(&low), keys_of(&chips));
        assert_eq!(
            low.iter()
                .find(|chip| chip.key == "system")
                .map(|c| c.count),
            Some(0)
        );
    }

    #[test]
    fn primary_tabs_are_static_entry_points_with_optional_counts() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();
        assert!(!settings.plugins.clipboard);

        // Top-level tabs always exist as entry points even with zero hits;
        // empty chips carry empty=true so the UI omits their count.
        let chips = reg.primary_chips_with_overrides(&settings, &[], "all", &[], false);
        assert_eq!(
            keys_of(&chips),
            vec!["all", "apps", "files", "tools", "system", "web"]
        );
        assert!(chips.iter().all(|chip| chip.empty && chip.count == 0));
        let chips = reg.primary_chips_with_overrides(&settings, &[], "all", &[], true);
        assert_eq!(chips.len(), 6);

        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(20 + i, "文件")));
        let chips = reg.primary_chips_with_overrides(&settings, &results, "all", &[], true);
        assert_eq!(
            keys_of(&chips),
            vec!["all", "apps", "files", "tools", "system", "web"]
        );
        let count_of = |key: &str| chips.iter().find(|c| c.key == key).map(|c| c.count);
        assert_eq!(count_of("apps"), Some(8));
        assert_eq!(count_of("files"), Some(8));
        assert_eq!(count_of("tools"), Some(0));
        assert!(chips.iter().filter(|c| c.count == 0).all(|c| c.empty));

        // Legacy unpin/hide_empty settings do not remove navigation entries.
        let mut unpinned = AppSettings::default();
        unpinned.pinned_scopes.insert("web".into(), false);
        unpinned.hide_empty_tabs = false;
        let reg_unpinned = ScopeRegistry::build(&[], &unpinned);
        let chips =
            reg_unpinned.primary_chips_with_overrides(&unpinned, &results, "all", &[], true);
        assert_eq!(
            keys_of(&chips),
            vec!["all", "apps", "files", "tools", "system", "web"]
        );
    }

    #[test]
    fn plugin_scopes_follow_the_visibility_table() {
        let reg = agent_registry(false);
        let settings = AppSettings::default();
        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(10 + i, "文件")));
        results.push(group_result(100, "其他"));

        // Zero-hit plugin scopes remain visible as entry tabs (empty count).
        let view = ScopeView::compute(&reg, &settings, &results, &[], "all", false);
        let agent = chip_of(&view.primary, "com.example.agent:agent").expect("plugin tab");
        assert_eq!(agent.count, 0);
        assert!(agent.empty);

        // Blank query keeps the same entry tabs.
        let view = ScopeView::compute(&reg, &settings, &results, &[], "all", true);
        assert!(chip_of(&view.primary, "com.example.agent:agent").is_some());

        // A single hit category no longer hides the bar.
        let few: Vec<SearchResult> = (0..2).map(|i| group_result(1 + i, "应用")).collect();
        let view = ScopeView::compute(&reg, &settings, &few, &[], "all", true);
        assert!(chip_of(&view.primary, "apps").is_some());
        assert!(chip_of(&view.primary, "com.example.agent:agent").is_some());
        let view = ScopeView::compute(&reg, &settings, &few, &[], "all", false);
        assert!(chip_of(&view.primary, "apps").is_some());

        // Locked zero-hit plugin scope stays active with an empty active chip.
        let view = ScopeView::compute(
            &reg,
            &settings,
            &results,
            &[],
            "com.example.agent:agent",
            false,
        );
        let active = chip_of(&view.primary, "com.example.agent:agent").expect("active tab");
        assert!(active.active);
        assert_eq!(active.count, 0);
        assert!(active.empty);
        assert!(!view.active_changed);
        assert_eq!(view.active_scope_id, "com.example.agent:agent");

        // Plugin hit results give the plugin tab a real count and active flag.
        let mut base: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        let mut plugin_results: Vec<SearchResult> =
            (0..2).map(|i| group_result(100 + i, "插件")).collect();
        for result in &mut plugin_results {
            result.plugin_id = Some("com.example.agent".into());
        }
        base.extend(plugin_results);
        let view = ScopeView::compute(
            &reg,
            &settings,
            &base,
            &[],
            "com.example.agent:opencode",
            false,
        );
        let top = chip_of(&view.primary, "com.example.agent:agent").expect("plugin parent chip");
        assert!(top.active);
        assert_eq!(top.count, 2);
    }

    #[test]
    fn sub_scope_chips_keep_plugin_and_active_children_and_threshold_builtin_only() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();
        let mut base: Vec<SearchResult> = (0..6).map(|i| group_result(1 + i, "应用")).collect();
        base.extend((0..6).map(|i| group_result(20 + i, "文件")));
        let chips = reg.sub_scope_chips_with_overrides(
            &settings,
            &base,
            "files",
            &[
                ("files:names", 5),
                ("files:folders", 0),
                ("files:content", 3),
            ],
            false,
        );
        assert_eq!(
            keys_of(&chips),
            vec!["files:folders", "files:names", "files:content"]
        );

        let only_one = reg.sub_scope_chips_with_overrides(
            &settings,
            &base,
            "files",
            &[
                ("files:names", 8),
                ("files:folders", 0),
                ("files:content", 0),
            ],
            false,
        );
        assert_eq!(
            keys_of(&only_one),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(only_one[0].empty && only_one[2].empty);

        // Active zero-hit child stays visible as the active empty chip.
        let active = reg.sub_scope_chips_with_overrides(
            &settings,
            &base,
            "files:content",
            &[
                ("files:folders", 2),
                ("files:names", 3),
                ("files:content", 0),
            ],
            false,
        );
        assert_eq!(
            keys_of(&active),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(
            active
                .iter()
                .any(|chip| chip.key == "files:content" && chip.active && chip.empty)
        );

        // Blank query keeps all child entry tabs.
        let blank_two = reg.sub_scope_chips_with_overrides(
            &settings,
            &base,
            "files",
            &[("files:names", 5), ("files:content", 3)],
            true,
        );
        assert_eq!(
            keys_of(&blank_two),
            vec!["files:folders", "files:names", "files:content"]
        );
        let blank_none = reg.sub_scope_chips_with_overrides(&settings, &base, "files", &[], true);
        assert_eq!(
            keys_of(&blank_none),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(
            blank_none
                .iter()
                .any(|chip| chip.key == "files:names" && chip.count == 6)
        );
        assert!(
            blank_none
                .iter()
                .any(|chip| chip.key == "files:folders" && chip.empty)
        );

        // Plugin child scopes are static entry tabs too.
        let plugin_reg = agent_registry(false);
        let mut plugin_base: Vec<SearchResult> =
            (0..6).map(|i| group_result(1 + i, "应用")).collect();
        plugin_base.extend((0..6).map(|i| group_result(20 + i, "文件")));
        let plugin_none = plugin_reg.sub_scope_chips_with_overrides(
            &settings,
            &plugin_base,
            "com.example.agent:agent",
            &[],
            false,
        );
        assert_eq!(
            keys_of(&plugin_none),
            vec!["com.example.agent:opencode", "com.example.agent:codex"]
        );
        assert!(plugin_none.iter().all(|chip| chip.empty));
        let plugin_two = plugin_reg.sub_scope_chips_with_overrides(
            &settings,
            &plugin_base,
            "com.example.agent:agent",
            &[
                ("com.example.agent:opencode", 2),
                ("com.example.agent:codex", 1),
            ],
            false,
        );
        assert_eq!(
            keys_of(&plugin_two),
            vec!["com.example.agent:opencode", "com.example.agent:codex"]
        );
        assert_eq!(plugin_two[0].count, 2);
        assert_eq!(plugin_two[1].count, 1);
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
    fn first_party_plugin_tabs_follow_visibility_and_threshold_rules() {
        let reg = first_party_agent_and_ide_registry(&AppSettings::default());
        let settings = AppSettings::default();
        let agent = "com.pipit.agent-sessions:agent-sessions";
        let ide = "com.pipit.ide-projects:ide-projects";
        assert!(reg.get(agent).is_some_and(|scope| scope.pinned));
        assert!(reg.get(ide).is_some_and(|scope| scope.pinned));

        // Every enabled top-level scope (including first-party plugin tabs) is
        // always present as a navigation entry, even for short/empty queries.
        for count in 1..=3u64 {
            let results: Vec<SearchResult> =
                (0..count).map(|i| group_result(i + 1, "应用")).collect();
            let chips = reg.primary_chips_with_overrides(&settings, &results, "all", &[], false);
            assert!(chip_of(&chips, "apps").is_some(), "short query {count}");
            assert!(chip_of(&chips, agent).is_some(), "agent tab {count}");
            assert!(chip_of(&chips, ide).is_some(), "ide tab {count}");
        }

        let chips = reg.primary_chips_with_overrides(&settings, &[], "all", &[], true);
        assert!(chip_of(&chips, agent).is_some());
        assert!(chip_of(&chips, ide).is_some());
        assert!(chips.iter().all(|chip| chip.empty));

        let mut browse: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        browse.extend((0..8).map(|i| group_result(20 + i, "文件")));
        let chips = reg.primary_chips_with_overrides(&settings, &browse, "all", &[], true);
        assert!(chip_of(&chips, "apps").is_some_and(|chip| chip.count == 8));
        assert!(chip_of(&chips, "files").is_some_and(|chip| chip.count == 8));
        assert!(chip_of(&chips, agent).is_some_and(|chip| chip.empty));

        // Sub bar: all available children are static entries regardless of hits.
        let agent_subs = reg.sub_scope_chips_with_overrides(&settings, &browse, agent, &[], true);
        assert_eq!(
            keys_of(&agent_subs),
            vec![
                "com.pipit.agent-sessions:codex",
                "com.pipit.agent-sessions:claude",
                "com.pipit.agent-sessions:opencode"
            ]
        );
        assert!(agent_subs.iter().all(|chip| chip.empty));
        let agent_two = reg.sub_scope_chips_with_overrides(
            &settings,
            &browse,
            agent,
            &[
                ("com.pipit.agent-sessions:codex", 2),
                ("com.pipit.agent-sessions:claude", 1),
            ],
            false,
        );
        assert_eq!(agent_two[0].count, 2);
        assert_eq!(agent_two[1].count, 1);
        assert!(agent_two[2].empty);
    }

    #[test]
    fn tabs_stay_visible_and_active_scope_never_depends_on_hit_counts() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();

        let apps: Vec<SearchResult> = (0..8).map(|i| group_result(100 + i, "应用")).collect();
        let chips = reg.primary_chips_with_overrides(&settings, &apps, "all", &[], false);
        assert!(chip_of(&chips, "apps").is_some_and(|chip| chip.count == 8));
        assert!(chip_of(&chips, "files").is_some_and(|chip| chip.empty));

        // A locked zero-hit active scope remains active and visible as an empty chip.
        let view = ScopeView::compute(&reg, &settings, &apps, &[], "web", false);
        assert!(chip_of(&view.primary, "web").is_some_and(|chip| chip.active && chip.empty));
        assert!(!view.active_changed);
        assert_eq!(view.active_scope_id, "web");
        assert!(chip_of(&view.primary, "all").is_some_and(|chip| !chip.active));

        // No results still keeps every enabled top-level tab available.
        let empty = ScopeView::compute(&reg, &settings, &[], &[], "web", false);
        assert!(empty.primary.len() >= 6);
        assert!(chip_of(&empty.primary, "web").is_some_and(|chip| chip.active));
    }

    #[test]
    fn active_sub_scope_keeps_parent_and_child_chips() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();
        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..2).map(|i| group_result(200 + i, "文件")));
        let overrides = [
            ("files:folders", 2usize),
            ("files:names", 3),
            ("files:content", 0),
        ];
        let view = ScopeView::compute(
            &reg,
            &settings,
            &results,
            &overrides,
            "files:content",
            false,
        );
        // The active child keeps its chip (empty count) alongside all siblings.
        assert!(!view.active_changed);
        assert_eq!(view.active_scope_id, "files:content");
        assert_eq!(view.active_primary, "files");
        let files_chip = chip_of(&view.primary, "files").expect("parent chip");
        assert!(files_chip.active);
        assert_eq!(
            keys_of(&view.sub),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(chip_of(&view.sub, "files:content").is_some_and(|chip| chip.active && chip.empty));
    }

    #[test]
    fn clipboard_disabled_excludes_clipboard_and_disabled_builtins() {
        let reg = ScopeRegistry::default();
        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(20 + i, "文件")));
        results.extend((0..3).map(|i| group_result(50 + i, "剪贴板")));

        let settings = AppSettings::default();
        let view = ScopeView::compute(&reg, &settings, &results, &[], "all", false);
        assert!(!keys_of(&view.primary).contains(&"clipboard"));

        // clipboard 未启用但被设为 active：不在可见集 → 回落 all。
        let view = ScopeView::compute(&reg, &settings, &results, &[], "clipboard", false);
        assert!(view.active_changed);
        assert_eq!(view.fell_back_from.as_deref(), Some("clipboard"));
        assert_eq!(view.active_scope_id, "all");
        assert!(chip_of(&view.primary, "all").is_some_and(|chip| chip.active));
        assert!(!keys_of(&view.primary).contains(&"clipboard"));

        // 启用后进入候选集并带命中数。
        let mut enabled = settings.clone();
        enabled.plugins.clipboard = true;
        let view = ScopeView::compute(&reg, &enabled, &results, &[], "all", false);
        assert_eq!(
            chip_of(&view.primary, "clipboard").map(|chip| chip.count),
            Some(3)
        );

        // files/web 关闭时同样不进入候选集；active 子 scope 回落到 all。
        let mut disabled = settings.clone();
        disabled.plugins.files = false;
        disabled.plugins.web_search = false;
        let view = ScopeView::compute(&reg, &disabled, &results, &[], "files:content", false);
        assert!(!keys_of(&view.primary).contains(&"files"));
        assert!(!keys_of(&view.primary).contains(&"web"));
        assert!(view.active_changed);
        assert_eq!(view.fell_back_from.as_deref(), Some("files:content"));
        assert_eq!(view.active_scope_id, "all");
    }

    #[test]
    fn declarative_plugin_scope_is_not_a_navigation_candidate() {
        let pkg = parse_package(
            "PIPIT-PLUGIN-V2
[plugin]
id = com.example.declarative-theme
name = Declarative
version = 1.0.0
runtime = declarative
[scope.panel]
label = 面板
pinned = true
",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }];
        let settings = AppSettings::default();
        let reg = ScopeRegistry::build(&installed, &settings);
        assert!(reg.contains("com.example.declarative-theme:panel"));
        let view = ScopeView::compute(&reg, &settings, &[], &[], "all", true);
        assert!(!keys_of(&view.primary).contains(&"com.example.declarative-theme:panel"));
        let view = ScopeView::compute(
            &reg,
            &settings,
            &[],
            &[],
            "com.example.declarative-theme:panel",
            false,
        );
        assert!(view.active_changed);
        assert_eq!(
            view.fell_back_from.as_deref(),
            Some("com.example.declarative-theme:panel")
        );
        assert_eq!(view.active_scope_id, "all");
    }

    #[test]
    fn unavailable_child_falls_back_to_visible_parent_primary() {
        let pkg = parse_package(
            "PIPIT-PLUGIN-V2
[plugin]
id = com.example.child-host
name = Child Host
version = 1.0.0
runtime = declarative
[scope.child]
label = 子入口
parent = host:files
pinned = true
",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }];
        let settings = AppSettings::default();
        let reg = ScopeRegistry::build(&installed, &settings);
        let child = "com.example.child-host:child";
        let view = ScopeView::compute(&reg, &settings, &[], &[], child, false);
        assert!(view.active_changed);
        assert_eq!(view.fell_back_from.as_deref(), Some(child));
        assert_eq!(view.active_scope_id, "files");
        assert_eq!(view.active_primary, "files");
        // With the display gate open the fallback target is the active chip.
        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(20 + i, "文件")));
        let view = ScopeView::compute(&reg, &settings, &results, &[], child, false);
        assert_eq!(view.active_scope_id, "files");
        assert!(chip_of(&view.primary, "files").is_some_and(|chip| chip.active));
    }

    #[test]
    fn unknown_active_scope_falls_back_and_alias_stays_canonical() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();
        let view = ScopeView::compute(&reg, &settings, &[], &[], "does-not-exist", false);
        assert!(view.active_changed);
        assert_eq!(view.fell_back_from.as_deref(), Some("does-not-exist"));
        assert_eq!(view.active_scope_id, "all");
        assert!(chip_of(&view.primary, "all").is_some_and(|chip| chip.active));
        assert!(view.primary.len() >= 6);

        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(20 + i, "文件")));
        let overrides = [
            ("files:folders", 0),
            ("files:names", 2),
            ("files:content", 2),
        ];
        let view = ScopeView::compute(&reg, &settings, &results, &overrides, "folders", false);
        assert!(!view.active_changed);
        assert_eq!(view.fell_back_from, None);
        assert_eq!(view.active_scope_id, "files:folders");
        assert_eq!(view.active_primary, "files");
        assert!(chip_of(&view.primary, "files").is_some_and(|chip| chip.active));
        assert_eq!(
            keys_of(&view.sub),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(chip_of(&view.sub, "files:folders").is_some_and(|chip| chip.active && chip.empty));
    }

    #[test]
    fn sub_scope_hide_empty_false_shows_all_candidate_children_as_gray() {
        let reg = ScopeRegistry::default();
        let mut settings = AppSettings::default();
        settings.hide_empty_tabs = false;
        let mut base: Vec<SearchResult> = (0..6).map(|i| group_result(1 + i, "应用")).collect();
        base.extend((0..6).map(|i| group_result(20 + i, "文件")));
        let overrides = [
            ("files:folders", 0),
            ("files:names", 3),
            ("files:content", 1),
        ];
        let view = ScopeView::compute(&reg, &settings, &base, &overrides, "files", false);
        assert_eq!(
            keys_of(&view.sub),
            vec!["files:folders", "files:names", "files:content"]
        );
        assert!(chip_of(&view.sub, "files:folders").is_some_and(|chip| chip.empty));

        let mut low: Vec<SearchResult> = (0..5).map(|i| group_result(1 + i, "应用")).collect();
        low.extend((0..4).map(|i| group_result(20 + i, "文件")));
        let view = ScopeView::compute(&reg, &settings, &low, &overrides, "files", false);
        assert!(chip_of(&view.primary, "files").is_some());
        assert_eq!(
            keys_of(&view.sub),
            vec!["files:folders", "files:names", "files:content"]
        );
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
            &AppSettings::default(),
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
    fn tab_ring_wraps_advances_through_all_visible_scopes_and_handles_edges() {
        let reg = ScopeRegistry::default();
        let settings = AppSettings::default();
        let mut results: Vec<SearchResult> = (0..8).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..8).map(|i| group_result(20 + i, "文件")));
        results.extend((0..4).map(|i| group_result(40 + i, "系统")));
        results.extend((0..4).map(|i| group_result(60 + i, "网页")));
        let view = ScopeView::compute(&reg, &settings, &results, &[], "all", false);
        let ring = view.primary_keys();
        assert_eq!(ring, vec!["all", "apps", "files", "tools", "system", "web"]);

        let mut current = "all".to_owned();
        let mut visited = vec![current.clone()];
        for _ in 0..ring.len() {
            current = view.cycle_primary(&reg, &current, 1);
            visited.push(current.clone());
        }
        assert_eq!(
            visited,
            vec!["all", "apps", "files", "tools", "system", "web", "all"]
        );

        let mut backward = "all".to_owned();
        let mut back_visited = vec![backward.clone()];
        for _ in 0..ring.len() {
            backward = view.cycle_primary(&reg, &backward, -1);
            back_visited.push(backward.clone());
        }
        assert_eq!(
            back_visited,
            vec!["all", "web", "system", "tools", "files", "apps", "all"]
        );

        // A sub scope resolves through its primary ancestor.
        assert_eq!(view.cycle_primary(&reg, "files:content", 1), "tools");
        assert_eq!(view.cycle_primary(&reg, "files:content", -1), "apps");

        // Current id missing from the ring: delta>0 -> first, delta<0 -> last.
        assert_eq!(view.cycle_primary(&reg, "clipboard", 1), "all");
        assert_eq!(view.cycle_primary(&reg, "clipboard", -1), "web");

        // Rings of length <= 1 and empty rings are no-ops.
        let single = vec!["all".to_owned()];
        assert_eq!(reg.cycle_visible_scope(&single, "all", 1), "all");
        assert_eq!(reg.cycle_visible_scope(&single, "files", 1), "files");
        let empty: Vec<String> = Vec::new();
        assert_eq!(reg.cycle_visible_scope(&empty, "files", 1), "files");

        // Sub ring: the primary parent is not in the ring so it lands by the
        // non-matching rule; all available children are in the ring.
        let sub_overrides = [
            ("files:folders", 3usize),
            ("files:names", 3),
            ("files:content", 3),
        ];
        let files_children: Vec<String> = reg
            .sub_scope_chips_with_overrides(&settings, &results, "files", &sub_overrides, false)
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
        let mut results: Vec<SearchResult> = (0..6).map(|i| group_result(1 + i, "应用")).collect();
        results.extend((0..6).map(|i| group_result(20 + i, "文件")));
        let chips = reg.sub_scope_chips_with_overrides(
            &AppSettings::default(),
            &results,
            "files",
            &[
                ("files:folders", 3usize),
                ("files:names", 3),
                ("files:content", 3),
            ],
            false,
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
