use pipit_protocol::LauncherItem;

const GROUPS: [&str; 4] = ["应用", "命令", "链接", "系统"];
const NAMES: [&str; 8] = [
    "浏览器",
    "代码编辑器",
    "终端",
    "项目面板",
    "Rust 开发者文档",
    "计算器",
    "剪贴板历史",
    "系统设置",
];

pub fn generate(count: usize) -> Vec<LauncherItem> {
    (0..count)
        .map(|index| {
            let group = GROUPS[index % GROUPS.len()];
            let name = NAMES[(index / GROUPS.len()) % NAMES.len()];
            let ordinal = index + 1;

            LauncherItem {
                id: ordinal as u64,
                title: format!("{name} · {group} {ordinal:04}"),
                subtitle: format!("确定性演示对象 · cargo build --release · item {ordinal:04}"),
                group: group.to_owned(),
                description: format!(
                    "用于验证虚拟列表和输入延迟的确定性演示对象，编号 {ordinal:04}。"
                ),
                icon_text: name.chars().next().unwrap_or('P').to_string(),
                icon_kind: match group {
                    "应用" => "app",
                    "链接" => "link",
                    "系统" => "system",
                    _ => "command",
                }
                .to_owned(),
                accent: (index % 6) as u8,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            }
        })
        .collect()
}

pub fn filter(items: &[LauncherItem], query: &str) -> Vec<LauncherItem> {
    let terms = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();

    if terms.is_empty() {
        return items.to_vec();
    }

    items
        .iter()
        .filter(|item| {
            let title = item.title.to_lowercase();
            let subtitle = item.subtitle.to_lowercase();
            let group = item.group.to_lowercase();
            terms
                .iter()
                .all(|term| title.contains(term) || subtitle.contains(term) || group.contains(term))
        })
        .cloned()
        .collect()
}

pub fn benchmark_queries() -> [&'static str; 8] {
    [
        "",
        "r",
        "rust",
        "终端",
        "cargo",
        "build 1",
        "系统 00",
        "不存在的结果",
    ]
}

pub fn selected_key(items: &[LauncherItem], preferred: Option<u64>) -> Option<u64> {
    preferred
        .filter(|key| items.iter().any(|item| item.id == *key))
        .or_else(|| items.first().map(|item| item.id))
}

#[cfg(test)]
mod tests {
    use super::{benchmark_queries, filter, generate, selected_key};

    #[test]
    fn generates_the_requested_number_of_stable_items() {
        let first = generate(1_000);
        let second = generate(1_000);

        assert_eq!(first.len(), 1_000);
        assert_eq!(first, second);
        assert_eq!(first[0].id, 1);
        assert!(first.iter().any(|item| item.title.contains('终')));
        assert!(first.iter().any(|item| item.title.contains("Rust")));
        assert!(generate(0).is_empty());
    }

    #[test]
    fn an_empty_query_returns_the_catalog_without_changing_order() {
        let items = generate(32);
        assert_eq!(filter(&items, ""), items);
        assert_eq!(filter(&items, " \t\n"), items);
    }

    #[test]
    fn every_non_empty_word_must_match_case_insensitively() {
        let items = generate(64);
        let result = filter(&items, "RUST cargo");

        assert!(!result.is_empty());
        assert!(result.iter().all(|item| {
            item.title.to_lowercase().contains("rust")
                && (item.title.to_lowercase().contains("cargo")
                    || item.subtitle.to_lowercase().contains("cargo"))
        }));
        assert!(filter(&items, "rust 不存在").is_empty());
    }

    #[test]
    fn selected_key_survives_filtering_when_possible() {
        let items = generate(100);
        let filtered = filter(&items, "终端");
        let existing = filtered[1].id;

        assert_eq!(selected_key(&filtered, Some(existing)), Some(existing));
        assert_eq!(selected_key(&filtered, Some(999_999)), Some(filtered[0].id));
        assert_eq!(selected_key(&[], Some(existing)), None);
    }

    #[test]
    fn benchmark_queries_exercise_empty_narrow_and_empty_result_cases() {
        let items = generate(1_000);
        let counts = benchmark_queries()
            .into_iter()
            .map(|query| filter(&items, query).len())
            .collect::<Vec<_>>();

        assert_eq!(counts[0], 1_000);
        assert!(counts[2] > 0);
        assert!(counts[3] > 0);
        assert_eq!(counts[7], 0);
    }
}
