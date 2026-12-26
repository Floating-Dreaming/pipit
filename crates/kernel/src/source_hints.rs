use std::collections::{HashMap, HashSet};

use pipit_protocol::LauncherItem;

pub const SOURCE_HINTS_GROUP_TITLE: &str = "在其他来源";
pub const MAX_SOURCE_HINTS: usize = 3;
pub const MAX_DISPLAY_QUERY_CHARS: usize = 48;
pub const MAX_HINT_TITLE_CHARS: usize = 96;
const HINT_ROW_ID_BASE: u64 = u64::MAX - 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestScopeCandidate {
    pub plugin_id: String,
    pub plugin_name: String,
    pub scope_id: String,
    pub scope_label: String,
    pub suggest_label: Option<String>,
    pub priority: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceHint {
    pub row_id: u64,
    pub title: String,
    pub subtitle: String,
    pub group: String,
    pub target_scope_id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub scope_label: String,
}

impl SourceHint {
    pub fn to_launcher_item(&self) -> LauncherItem {
        LauncherItem {
            id: self.row_id,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            description: String::new(),
            group: self.group.clone(),
            icon_text: self
                .scope_label
                .chars()
                .next()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "插".to_owned()),
            icon_kind: "plugin".to_owned(),
            accent: 4,
            shortcut: "Enter".to_owned(),
            icon: None,
            is_header: false,
        }
    }
}

pub fn generate_source_hints(
    enabled: bool,
    resolved_scope_id: &str,
    inline_triggered: bool,
    active_tool: bool,
    raw_query: &str,
    candidates: &[SuggestScopeCandidate],
) -> Vec<SourceHint> {
    if !enabled
        || active_tool
        || inline_triggered
        || resolved_scope_id != "all"
        || candidates.is_empty()
    {
        return Vec::new();
    }
    let query = raw_query.trim();
    if query.is_empty() {
        return Vec::new();
    }

    let mut best_by_plugin: HashMap<&str, &SuggestScopeCandidate> = HashMap::new();
    for candidate in candidates {
        match best_by_plugin.get(candidate.plugin_id.as_str()) {
            Some(current) if !candidate_beats(candidate, current) => {}
            _ => {
                best_by_plugin.insert(candidate.plugin_id.as_str(), candidate);
            }
        }
    }

    let mut selected: Vec<&SuggestScopeCandidate> = best_by_plugin.into_values().collect();
    selected.sort_by(|left, right| {
        right
            .priority
            .cmp(&left.priority)
            .then_with(|| left.plugin_id.cmp(&right.plugin_id))
            .then_with(|| left.scope_id.cmp(&right.scope_id))
    });

    // Defensive: registry scope ids are unique, but keep target dedupe if a
    // caller supplies overlapping candidates.
    let mut seen_targets = HashSet::new();
    let mut hints = Vec::new();
    for candidate in selected {
        if !seen_targets.insert(candidate.scope_id.as_str()) {
            continue;
        }
        let idx = hints.len();
        hints.push(build_hint(candidate, query, idx));
        if hints.len() >= MAX_SOURCE_HINTS {
            break;
        }
    }
    hints
}

fn candidate_beats(left: &SuggestScopeCandidate, right: &SuggestScopeCandidate) -> bool {
    left.priority > right.priority
        || (left.priority == right.priority && left.scope_id < right.scope_id)
}

fn build_hint(candidate: &SuggestScopeCandidate, query: &str, idx: usize) -> SourceHint {
    let display_query = truncate_display_query(query);
    let raw_title = match &candidate.suggest_label {
        Some(template) => template.replace("{query}", &display_query),
        None => format!("在「{}」中搜索 “{}”", candidate.scope_label, display_query),
    };
    SourceHint {
        row_id: HINT_ROW_ID_BASE - idx as u64,
        title: truncate_title(&raw_title),
        subtitle: format!("Enter 进入「{}」", candidate.scope_label),
        group: candidate.scope_label.clone(),
        target_scope_id: candidate.scope_id.clone(),
        plugin_id: candidate.plugin_id.clone(),
        plugin_name: candidate.plugin_name.clone(),
        scope_label: candidate.scope_label.clone(),
    }
}

fn truncate_display_query(query: &str) -> String {
    if query.chars().count() <= MAX_DISPLAY_QUERY_CHARS {
        return query.to_owned();
    }
    let mut truncated: String = query.chars().take(MAX_DISPLAY_QUERY_CHARS).collect();
    truncated.push('…');
    truncated
}

fn truncate_title(title: &str) -> String {
    if title.chars().count() <= MAX_HINT_TITLE_CHARS {
        return title.to_owned();
    }
    let mut truncated: String = title
        .chars()
        .take(MAX_HINT_TITLE_CHARS.saturating_sub(1))
        .collect();
    truncated.push('…');
    truncated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        plugin_id: &str,
        scope_id: &str,
        label: &str,
        priority: u8,
        suggest_label: Option<&str>,
    ) -> SuggestScopeCandidate {
        SuggestScopeCandidate {
            plugin_id: plugin_id.to_owned(),
            plugin_name: plugin_id.to_owned(),
            scope_id: format!("{plugin_id}:{scope_id}"),
            scope_label: label.to_owned(),
            suggest_label: suggest_label.map(str::to_owned),
            priority,
        }
    }

    fn translate() -> SuggestScopeCandidate {
        candidate(
            "com.pipit.translate",
            "translate",
            "翻译",
            80,
            Some("翻译 “{query}”"),
        )
    }

    #[test]
    fn generation_requires_enabled_all_scope_non_inline_query_without_tool() {
        let candidates = vec![translate()];
        assert!(generate_source_hints(false, "all", false, false, "你好", &candidates).is_empty());
        assert!(generate_source_hints(true, "apps", false, false, "你好", &candidates).is_empty());
        assert!(generate_source_hints(true, "all", true, false, "你好", &candidates).is_empty());
        assert!(generate_source_hints(true, "all", false, true, "你好", &candidates).is_empty());
        assert!(generate_source_hints(true, "all", false, false, "", &candidates).is_empty());
        assert!(generate_source_hints(true, "all", false, false, "   \t", &candidates).is_empty());
        assert!(generate_source_hints(true, "all", false, false, "你好", &[]).is_empty());
    }

    #[test]
    fn keeps_one_hint_per_plugin_and_orders_by_priority_then_ids() {
        let candidates = vec![
            candidate("com.example.b", "z", "B1", 60, None),
            candidate("com.example.b", "a", "B2", 60, None),
            candidate("com.example.a", "z", "A1", 60, None),
            candidate("com.example.a", "a", "A2", 70, None),
            candidate("com.example.c", "one", "C1", 90, None),
        ];
        let hints = generate_source_hints(true, "all", false, false, "hi", &candidates);
        let targets: Vec<&str> = hints
            .iter()
            .map(|hint| hint.target_scope_id.as_str())
            .collect();
        assert_eq!(
            targets,
            vec!["com.example.c:one", "com.example.a:a", "com.example.b:a"]
        );
        // Per-plugin selection: highest priority first, then lowest scope_id.
        assert!(hints.iter().all(|hint| {
            hint.plugin_id != "com.example.a" || hint.target_scope_id.ends_with(":a")
        }));
    }

    #[test]
    fn caps_at_three_and_dedupes_target_scopes() {
        let candidates = vec![
            candidate("com.example.a", "one", "A", 90, None),
            candidate("com.example.b", "two", "B", 80, None),
            candidate("com.example.c", "three", "C", 70, None),
            candidate("com.example.d", "four", "D", 60, None),
        ];
        let hints = generate_source_hints(true, "all", false, false, "hi", &candidates);
        assert_eq!(hints.len(), MAX_SOURCE_HINTS);
        assert_eq!(hints[0].plugin_id, "com.example.a");
        assert_eq!(hints[2].plugin_id, "com.example.c");

        let mut duplicated = candidates.clone();
        duplicated.push(candidate("com.example.a", "one", "A duplicate", 10, None));
        let hints = generate_source_hints(true, "all", false, false, "hi", &duplicated);
        assert_eq!(hints.len(), 3);
        assert_eq!(
            hints
                .iter()
                .filter(|hint| hint.target_scope_id == "com.example.a:one")
                .count(),
            1
        );

        let overlapping = vec![
            candidate("com.example.a", "one", "A", 90, None),
            SuggestScopeCandidate {
                plugin_id: "com.example.b".to_owned(),
                plugin_name: "com.example.b".to_owned(),
                scope_id: "com.example.a:one".to_owned(),
                scope_label: "Dup".to_owned(),
                suggest_label: None,
                priority: 80,
            },
        ];
        let hints = generate_source_hints(true, "all", false, false, "hi", &overlapping);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].target_scope_id, "com.example.a:one");
    }

    #[test]
    fn uses_suggest_label_replaces_query_and_formats_default_text() {
        let hints = generate_source_hints(true, "all", false, false, "  你好  ", &[translate()]);
        assert_eq!(hints.len(), 1);
        let hint = &hints[0];
        assert_eq!(hint.title, "翻译 “你好”");
        assert_eq!(hint.subtitle, "Enter 进入「翻译」");
        assert_eq!(hint.group, "翻译");
        assert_eq!(hint.target_scope_id, "com.pipit.translate:translate");
        assert_eq!(hint.plugin_id, "com.pipit.translate");
        assert_eq!(hint.plugin_name, "com.pipit.translate");
        assert_eq!(hint.scope_label, "翻译");

        let default_label = candidate("com.example.x", "find", "查找", 50, None);
        let hints = generate_source_hints(true, "all", false, false, "你好", &[default_label]);
        assert_eq!(hints[0].title, "在「查找」中搜索 “你好”");

        let no_placeholder = candidate("com.example.y", "open", "打开", 50, Some("直接打开"));
        let hints = generate_source_hints(true, "all", false, false, "你好", &[no_placeholder]);
        assert_eq!(hints[0].title, "直接打开");
    }

    #[test]
    fn truncates_display_query_to_48_chars_on_unicode_boundaries() {
        let query = "你".repeat(60);
        let hints = generate_source_hints(true, "all", false, false, &query, &[translate()]);
        let expected_query = format!("{}…", "你".repeat(MAX_DISPLAY_QUERY_CHARS));
        assert_eq!(hints[0].title, format!("翻译 “{expected_query}”"));
        assert!(hints[0].title.chars().count() <= MAX_HINT_TITLE_CHARS);

        let exact = "a".repeat(MAX_DISPLAY_QUERY_CHARS);
        let hints = generate_source_hints(true, "all", false, false, &exact, &[translate()]);
        assert!(!hints[0].title.contains('…'));
    }

    #[test]
    fn caps_whole_title_at_96_chars() {
        let long_label = "标".repeat(64);
        let candidate = candidate(
            "com.example.long",
            "scope",
            "范围",
            50,
            Some(&format!("{long_label} {{query}}")),
        );
        let query = "查".repeat(60);
        let hints = generate_source_hints(true, "all", false, false, &query, &[candidate]);
        let title = &hints[0].title;
        assert_eq!(title.chars().count(), MAX_HINT_TITLE_CHARS);
        assert!(title.ends_with('…'));
        assert!(title.is_char_boundary(title.len()));
    }

    #[test]
    fn row_ids_are_reserved_and_deterministic() {
        let candidates = vec![
            candidate("com.example.a", "one", "A", 90, None),
            candidate("com.example.b", "two", "B", 80, None),
            candidate("com.example.c", "three", "C", 70, None),
        ];
        let first = generate_source_hints(true, "all", false, false, "hi", &candidates);
        let second = generate_source_hints(true, "all", false, false, "hi", &candidates);
        assert_eq!(first, second);
        for (idx, hint) in first.iter().enumerate() {
            assert_eq!(hint.row_id, u64::MAX - 200_000 - idx as u64);
            let item = hint.to_launcher_item();
            assert_eq!(item.id, hint.row_id);
            assert!(!item.is_header);
            assert_eq!(item.title, hint.title);
            assert_eq!(item.subtitle, hint.subtitle);
            assert_eq!(item.group, hint.group);
        }
    }
}
