//! Dynamic detail blocks and dynamic action specifications returned by
//! third-party plugins, plus deterministic, dependency-free validation helpers.
//!
//! Types, constants, and bounds mirror `pipit_protocol::detail` exactly so the
//! SDK and host accept and reject the same payloads.

use crate::QueryItem;

pub const MAX_DETAIL_BLOCKS: usize = 24;
pub const MAX_DETAIL_BYTES: usize = 16 * 1024;
pub const MAX_DETAIL_ACTIONS: usize = 6;
pub const MAX_DETAIL_LIST_ITEMS: usize = 16;
pub const MAX_DYNAMIC_SECONDARY_ACTIONS: usize = 6;
pub const MAX_DETAIL_ITEMS_PER_QUERY: usize = 16;
pub const MAX_TOTAL_DETAIL_BYTES_PER_QUERY: usize = 64 * 1024;

pub const MAX_DYNAMIC_ACTION_LABEL_CHARS: usize = 64;
pub const MAX_DYNAMIC_ACTION_LABEL_BYTES: usize = 256;
pub const MAX_DYNAMIC_ACTION_KIND_BYTES: usize = 32;
pub const MAX_DYNAMIC_ACTION_VALUE_BYTES: usize = 64 * 1024;
pub const MAX_DYNAMIC_ACTION_ARGUMENT_BYTES: usize = 8192;
pub const MAX_DETAIL_TITLE_BYTES: usize = 256;
pub const MAX_DETAIL_SUBTITLE_BYTES: usize = 512;
pub const MAX_DETAIL_HEADING_BYTES: usize = 256;
pub const MAX_DETAIL_PARAGRAPH_BYTES: usize = 4096;
pub const MAX_DETAIL_KEY_BYTES: usize = 128;
pub const MAX_DETAIL_VALUE_BYTES: usize = 4096;
pub const MAX_DETAIL_LIST_TITLE_BYTES: usize = 128;
pub const MAX_DETAIL_LIST_ITEM_BYTES: usize = 512;
pub const MAX_DETAIL_LIST_TOTAL_BYTES: usize = 4096;
pub const MAX_DETAIL_COPYABLE_LABEL_CHARS: usize = 64;
pub const MAX_DETAIL_COPYABLE_LABEL_BYTES: usize = MAX_DETAIL_COPYABLE_LABEL_CHARS * 4;
pub const MAX_DETAIL_NOTICE_BYTES: usize = 1024;

pub const DYNAMIC_ACTION_KINDS: &[&str] = &[
    "copy_text",
    "open_url",
    "notify",
    "enter_scope",
    "retry_query",
    "open_plugin_settings",
    "plugin_command",
];

/// Returns the closed whitelist of dynamic action kinds allowed in detail
/// actions and dynamic secondary actions.
pub fn allowed_dynamic_action_kinds() -> &'static [&'static str] {
    DYNAMIC_ACTION_KINDS
}

/// Returns whether `kind` is one of the whitelisted dynamic action kinds.
pub fn is_allowed_dynamic_action_kind(kind: &str) -> bool {
    DYNAMIC_ACTION_KINDS.contains(&kind)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicActionSpec {
    pub label: String,
    pub action_kind: String,
    pub action_value: String,
    pub action_argument: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeTone {
    Info,
    Warning,
    Error,
}

impl NoticeTone {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailBlock {
    Heading {
        text: String,
    },
    Paragraph {
        text: String,
    },
    KeyValue {
        key: String,
        value: String,
        copyable: bool,
    },
    List {
        title: Option<String>,
        items: Vec<String>,
    },
    Copyable {
        label: String,
        text: String,
    },
    Notice {
        tone: NoticeTone,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicDetailAction {
    pub spec: DynamicActionSpec,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicDetail {
    pub title: String,
    pub subtitle: String,
    pub blocks: Vec<DetailBlock>,
    pub actions: Vec<DynamicDetailAction>,
}

impl DynamicDetail {
    /// Deterministic total detail size: the sum of the UTF-8 byte lengths of
    /// every string held by the detail (`title`, `subtitle`, every block's
    /// string fields, and every action spec's four strings). Fixed structural
    /// overhead is not counted. Bounded by `MAX_DETAIL_BYTES` per detail and
    /// `MAX_TOTAL_DETAIL_BYTES_PER_QUERY` across a query result.
    pub fn encoded_bytes(&self) -> usize {
        let mut total = self.title.len() + self.subtitle.len();
        for block in &self.blocks {
            total += match block {
                DetailBlock::Heading { text } => text.len(),
                DetailBlock::Paragraph { text } => text.len(),
                DetailBlock::KeyValue { key, value, .. } => key.len() + value.len(),
                DetailBlock::List { title, items } => {
                    title.as_ref().map_or(0, String::len)
                        + items.iter().map(String::len).sum::<usize>()
                }
                DetailBlock::Copyable { label, text } => label.len() + text.len(),
                DetailBlock::Notice { text, .. } => text.len(),
            };
        }
        for action in &self.actions {
            total += action.spec.label.len()
                + action.spec.action_kind.len()
                + action.spec.action_value.len()
                + action.spec.action_argument.len();
        }
        total
    }
}

fn check_text(field: &str, value: &str, max_bytes: usize) -> Result<(), String> {
    if value.len() > max_bytes {
        return Err(format!(
            "{field} is {} bytes, exceeding {max_bytes} bytes",
            value.len()
        ));
    }
    if value
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
    {
        return Err(format!(
            "{field} contains a disallowed control character or NUL"
        ));
    }
    Ok(())
}

fn check_non_empty_text(field: &str, value: &str, max_bytes: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    check_text(field, value, max_bytes)
}

fn check_single_line(field: &str, value: &str, max_bytes: Option<usize>) -> Result<(), String> {
    if let Some(max_bytes) = max_bytes
        && value.len() > max_bytes
    {
        return Err(format!(
            "{field} is {} bytes, exceeding {max_bytes} bytes",
            value.len()
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(format!(
            "{field} must be a single line without control characters"
        ));
    }
    Ok(())
}

fn check_non_empty_single_line(field: &str, value: &str, max_bytes: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    check_single_line(field, value, Some(max_bytes))
}

/// Validates one dynamic action spec: a non-empty single-line `label`, a
/// whitelisted `action_kind`, and bounded `action_value` / `action_argument`
/// text fields. The text fields allow newlines and tabs so text payloads such
/// as multi-paragraph translations can be copied verbatim, and reject other
/// control characters and NUL.
pub fn validate_dynamic_action_spec(spec: &DynamicActionSpec) -> Result<(), String> {
    if spec.label.trim().is_empty() {
        return Err("action label must not be empty".to_owned());
    }
    if spec.label.chars().count() > MAX_DYNAMIC_ACTION_LABEL_CHARS {
        return Err(format!(
            "action label exceeds {MAX_DYNAMIC_ACTION_LABEL_CHARS} characters"
        ));
    }
    check_single_line(
        "action label",
        &spec.label,
        Some(MAX_DYNAMIC_ACTION_LABEL_BYTES),
    )?;
    if !is_allowed_dynamic_action_kind(&spec.action_kind) {
        return Err(format!(
            "unsupported dynamic action kind `{}`",
            spec.action_kind
        ));
    }
    check_text(
        "action value",
        &spec.action_value,
        MAX_DYNAMIC_ACTION_VALUE_BYTES,
    )?;
    check_text(
        "action argument",
        &spec.action_argument,
        MAX_DYNAMIC_ACTION_ARGUMENT_BYTES,
    )?;
    Ok(())
}

/// Validates one detail block against its per-kind bounds.
pub fn validate_detail_block(block: &DetailBlock) -> Result<(), String> {
    match block {
        DetailBlock::Heading { text } => {
            check_non_empty_text("heading.text", text, MAX_DETAIL_HEADING_BYTES)
        }
        DetailBlock::Paragraph { text } => {
            check_non_empty_text("paragraph.text", text, MAX_DETAIL_PARAGRAPH_BYTES)
        }
        DetailBlock::KeyValue { key, value, .. } => {
            check_non_empty_single_line("key_value.key", key, MAX_DETAIL_KEY_BYTES)?;
            check_non_empty_text("key_value.value", value, MAX_DETAIL_VALUE_BYTES)
        }
        DetailBlock::List { title, items } => {
            if let Some(title) = title {
                if title.trim().is_empty() {
                    return Err("list.title must not be empty when present".to_owned());
                }
                check_text("list.title", title, MAX_DETAIL_LIST_TITLE_BYTES)?;
            }
            if items.len() > MAX_DETAIL_LIST_ITEMS {
                return Err(format!(
                    "list has {} items, exceeding {MAX_DETAIL_LIST_ITEMS}",
                    items.len()
                ));
            }
            let mut total = 0usize;
            for (index, item) in items.iter().enumerate() {
                check_non_empty_text(
                    &format!("list.items[{index}]"),
                    item,
                    MAX_DETAIL_LIST_ITEM_BYTES,
                )?;
                total += item.len();
            }
            if total > MAX_DETAIL_LIST_TOTAL_BYTES {
                return Err(format!(
                    "list items total {total} bytes, exceeding {MAX_DETAIL_LIST_TOTAL_BYTES} bytes"
                ));
            }
            Ok(())
        }
        DetailBlock::Copyable { label, text } => {
            if label.trim().is_empty() {
                return Err("copyable.label must not be empty".to_owned());
            }
            if label.chars().count() > MAX_DETAIL_COPYABLE_LABEL_CHARS {
                return Err(format!(
                    "copyable.label exceeds {MAX_DETAIL_COPYABLE_LABEL_CHARS} characters"
                ));
            }
            check_single_line("copyable.label", label, None)?;
            check_non_empty_text("copyable.text", text, MAX_DETAIL_VALUE_BYTES)
        }
        DetailBlock::Notice { text, .. } => {
            check_non_empty_text("notice.text", text, MAX_DETAIL_NOTICE_BYTES)
        }
    }
}

/// Validates a whole dynamic detail: field bounds, block count, block shapes,
/// action count, at most one primary action, and total size.
pub fn validate_detail(detail: &DynamicDetail) -> Result<(), String> {
    check_text("detail.title", &detail.title, MAX_DETAIL_TITLE_BYTES)?;
    check_text(
        "detail.subtitle",
        &detail.subtitle,
        MAX_DETAIL_SUBTITLE_BYTES,
    )?;
    if detail.blocks.len() > MAX_DETAIL_BLOCKS {
        return Err(format!(
            "detail has {} blocks, exceeding {MAX_DETAIL_BLOCKS}",
            detail.blocks.len()
        ));
    }
    for (index, block) in detail.blocks.iter().enumerate() {
        validate_detail_block(block).map_err(|err| format!("block {index}: {err}"))?;
    }
    if detail.actions.len() > MAX_DETAIL_ACTIONS {
        return Err(format!(
            "detail has {} actions, exceeding {MAX_DETAIL_ACTIONS}",
            detail.actions.len()
        ));
    }
    let primary_actions = detail
        .actions
        .iter()
        .filter(|action| action.primary)
        .count();
    if primary_actions > 1 {
        return Err(format!(
            "detail has {primary_actions} primary actions, at most 1 is allowed"
        ));
    }
    for (index, action) in detail.actions.iter().enumerate() {
        validate_dynamic_action_spec(&action.spec)
            .map_err(|err| format!("action {index}: {err}"))?;
    }
    let size = detail.encoded_bytes();
    if size > MAX_DETAIL_BYTES {
        return Err(format!(
            "detail size {size} bytes, exceeding {MAX_DETAIL_BYTES} bytes"
        ));
    }
    Ok(())
}

fn validate_query_item_base(item: &QueryItem) -> Result<(), String> {
    let fields = [
        ("id", item.id.len(), 128usize),
        ("title", item.title.len(), 256),
        ("subtitle", item.subtitle.len(), 512),
        ("icon_kind", item.icon_kind.len(), 64),
        ("action_kind", item.action_kind.len(), 32),
        ("action_value", item.action_value.len(), 64 * 1024),
        ("action_argument", item.action_argument.len(), 8192),
    ];
    for (field, len, max) in fields {
        if len > max {
            return Err(format!(
                "QueryResult item {field} is {len} bytes, exceeding {max} bytes"
            ));
        }
    }
    Ok(())
}

/// Validates one query item: base field bounds, `secondary_actions`, and its
/// `detail`. Per-query limits (detail item count and total detail bytes) are
/// enforced by [`validate_query_items`].
pub fn validate_query_item(item: &QueryItem) -> Result<(), String> {
    validate_query_item_base(item)?;
    if item.secondary_actions.len() > MAX_DYNAMIC_SECONDARY_ACTIONS {
        return Err(format!(
            "item has {} secondary_actions, exceeding {MAX_DYNAMIC_SECONDARY_ACTIONS}",
            item.secondary_actions.len()
        ));
    }
    for (action_index, action) in item.secondary_actions.iter().enumerate() {
        validate_dynamic_action_spec(action)
            .map_err(|err| format!("secondary_actions[{action_index}]: {err}"))?;
    }
    if let Some(detail) = &item.detail {
        validate_detail(detail)?;
    }
    Ok(())
}

/// Validates a query result's items: base field bounds, per-item
/// `secondary_actions`, each present `detail`, the number of items with
/// detail, and the total detail size across the query. Mirrors
/// `pipit_protocol::detail::validate_query_items` plus the v4 encoder's base
/// field bounds.
pub fn validate_query_items(items: &[QueryItem]) -> Result<(), String> {
    let mut detail_items = 0usize;
    let mut total_detail_bytes = 0usize;
    for (index, item) in items.iter().enumerate() {
        validate_query_item_base(item)?;
        if item.secondary_actions.len() > MAX_DYNAMIC_SECONDARY_ACTIONS {
            return Err(format!(
                "item {index} has {} secondary_actions, exceeding {MAX_DYNAMIC_SECONDARY_ACTIONS}",
                item.secondary_actions.len()
            ));
        }
        for (action_index, action) in item.secondary_actions.iter().enumerate() {
            validate_dynamic_action_spec(action)
                .map_err(|err| format!("item {index} secondary_actions[{action_index}]: {err}"))?;
        }
        if let Some(detail) = &item.detail {
            validate_detail(detail).map_err(|err| format!("item {index} detail: {err}"))?;
            detail_items += 1;
            if detail_items > MAX_DETAIL_ITEMS_PER_QUERY {
                return Err(format!(
                    "QueryResult has {detail_items} items with detail, exceeding {MAX_DETAIL_ITEMS_PER_QUERY}"
                ));
            }
            total_detail_bytes = total_detail_bytes.saturating_add(detail.encoded_bytes());
            if total_detail_bytes > MAX_TOTAL_DETAIL_BYTES_PER_QUERY {
                return Err(format!(
                    "QueryResult total detail size {total_detail_bytes} bytes, exceeding {MAX_TOTAL_DETAIL_BYTES_PER_QUERY} bytes"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_action(kind: &str) -> DynamicActionSpec {
        DynamicActionSpec {
            label: "Copy".into(),
            action_kind: kind.into(),
            action_value: "value".into(),
            action_argument: String::new(),
        }
    }

    fn sample_detail() -> DynamicDetail {
        DynamicDetail {
            title: "Detail".into(),
            subtitle: "Subtitle".into(),
            blocks: vec![
                DetailBlock::Heading {
                    text: "Heading".into(),
                },
                DetailBlock::Paragraph {
                    text: "Line one\nLine two\tTab".into(),
                },
                DetailBlock::KeyValue {
                    key: "key".into(),
                    value: "value".into(),
                    copyable: true,
                },
                DetailBlock::List {
                    title: Some("Items".into()),
                    items: vec!["one".into(), "two".into()],
                },
                DetailBlock::Copyable {
                    label: "Copy".into(),
                    text: "copy me".into(),
                },
                DetailBlock::Notice {
                    tone: NoticeTone::Warning,
                    text: "careful".into(),
                },
            ],
            actions: vec![DynamicDetailAction {
                spec: sample_action("copy_text"),
                primary: true,
            }],
        }
    }

    fn item_with(
        detail: Option<DynamicDetail>,
        secondary_actions: Vec<DynamicActionSpec>,
    ) -> QueryItem {
        QueryItem {
            id: "item".into(),
            title: "Item".into(),
            subtitle: String::new(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: "hello".into(),
            action_argument: String::new(),
            secondary_actions,
            detail,
        }
    }

    #[test]
    fn accepts_every_block_type_and_whitelisted_action_kind() {
        let detail = sample_detail();
        validate_detail(&detail).expect("sample detail is valid");
        assert!(detail.encoded_bytes() > 0);

        for kind in allowed_dynamic_action_kinds() {
            let spec = sample_action(kind);
            validate_dynamic_action_spec(&spec).expect("whitelisted kind");
            assert!(is_allowed_dynamic_action_kind(kind));
        }
        assert!(validate_dynamic_action_spec(&sample_action("fill_query")).is_err());
        assert!(validate_dynamic_action_spec(&sample_action("unknown")).is_err());
        assert!(validate_dynamic_action_spec(&sample_action("")).is_err());
    }

    #[test]
    fn rejects_control_characters_and_required_empty_fields() {
        let control_action = DynamicActionSpec {
            label: "bad\nlabel".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&control_action).is_err());

        let nul_value = DynamicActionSpec {
            action_value: "a\0b".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&nul_value).is_err());

        let carriage_return_value = DynamicActionSpec {
            action_value: "a\rb".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&carriage_return_value).is_err());

        let multiline_value = DynamicActionSpec {
            action_value: "line1\nline2\tTab".into(),
            ..sample_action("copy_text")
        };
        validate_dynamic_action_spec(&multiline_value)
            .expect("action value allows newlines and tabs");

        let multiline_argument = DynamicActionSpec {
            action_argument: "line1\nline2\tTab".into(),
            ..sample_action("copy_text")
        };
        validate_dynamic_action_spec(&multiline_argument)
            .expect("action argument allows newlines and tabs");

        let carriage_return_argument = DynamicActionSpec {
            action_argument: "a\rb".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&carriage_return_argument).is_err());

        let nul_argument = DynamicActionSpec {
            action_argument: "a\0b".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&nul_argument).is_err());

        let tab_label = DynamicActionSpec {
            label: "bad\tlabel".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&tab_label).is_err());

        let empty_label = DynamicActionSpec {
            label: "   ".into(),
            ..sample_action("copy_text")
        };
        assert!(validate_dynamic_action_spec(&empty_label).is_err());

        let mut detail = sample_detail();
        detail.blocks = vec![DetailBlock::Paragraph {
            text: "bad\u{0007}bell".into(),
        }];
        assert!(validate_detail(&detail).is_err());

        detail.blocks = vec![DetailBlock::Paragraph { text: "   ".into() }];
        assert!(validate_detail(&detail).is_err());

        detail.blocks = vec![DetailBlock::Notice {
            tone: NoticeTone::Info,
            text: "line1\r\nline2".into(),
        }];
        assert!(validate_detail(&detail).is_err());
    }

    #[test]
    fn enforces_block_count_and_action_primary_limits() {
        let mut detail = sample_detail();
        detail.blocks = (0..=MAX_DETAIL_BLOCKS)
            .map(|index| DetailBlock::Heading {
                text: format!("h{index}"),
            })
            .collect();
        assert!(validate_detail(&detail).is_err());
        detail.blocks.truncate(MAX_DETAIL_BLOCKS);
        assert!(validate_detail(&detail).is_ok());

        detail = sample_detail();
        detail.actions = (0..=MAX_DETAIL_ACTIONS)
            .map(|index| DynamicDetailAction {
                spec: sample_action("copy_text"),
                primary: index == 0,
            })
            .collect();
        assert!(validate_detail(&detail).is_err());
        detail.actions.truncate(MAX_DETAIL_ACTIONS);
        assert!(validate_detail(&detail).is_ok());

        detail = sample_detail();
        detail.actions = vec![
            DynamicDetailAction {
                spec: sample_action("copy_text"),
                primary: true,
            },
            DynamicDetailAction {
                spec: sample_action("open_url"),
                primary: true,
            },
        ];
        assert!(validate_detail(&detail).is_err());
    }

    #[test]
    fn enforces_per_block_field_limits_and_boundaries() {
        let heading = |len: usize| DynamicDetail {
            title: String::new(),
            subtitle: String::new(),
            blocks: vec![DetailBlock::Heading {
                text: "a".repeat(len),
            }],
            actions: Vec::new(),
        };
        assert!(validate_detail(&heading(MAX_DETAIL_HEADING_BYTES)).is_ok());
        assert!(validate_detail(&heading(MAX_DETAIL_HEADING_BYTES + 1)).is_err());

        let paragraph = |len: usize| DetailBlock::Paragraph {
            text: "a".repeat(len),
        };
        assert!(validate_detail_block(&paragraph(MAX_DETAIL_PARAGRAPH_BYTES)).is_ok());
        assert!(validate_detail_block(&paragraph(MAX_DETAIL_PARAGRAPH_BYTES + 1)).is_err());

        let key_value = |key_len: usize, value_len: usize| DetailBlock::KeyValue {
            key: "k".repeat(key_len),
            value: "v".repeat(value_len),
            copyable: false,
        };
        assert!(
            validate_detail_block(&key_value(MAX_DETAIL_KEY_BYTES, MAX_DETAIL_VALUE_BYTES)).is_ok()
        );
        assert!(validate_detail_block(&key_value(MAX_DETAIL_KEY_BYTES + 1, 1)).is_err());
        assert!(validate_detail_block(&key_value(1, MAX_DETAIL_VALUE_BYTES + 1)).is_err());
        assert!(
            validate_detail_block(&DetailBlock::KeyValue {
                key: "k\n".into(),
                value: "v".into(),
                copyable: false,
            })
            .is_err()
        );

        let list = |count: usize, item_len: usize, title: Option<String>| DetailBlock::List {
            title,
            items: (0..count).map(|_| "i".repeat(item_len)).collect(),
        };
        assert!(validate_detail_block(&list(MAX_DETAIL_LIST_ITEMS, 1, Some("t".into()))).is_ok());
        assert!(validate_detail_block(&list(MAX_DETAIL_LIST_ITEMS + 1, 1, None)).is_err());
        assert!(validate_detail_block(&list(1, MAX_DETAIL_LIST_ITEM_BYTES, None)).is_ok());
        assert!(validate_detail_block(&list(1, MAX_DETAIL_LIST_ITEM_BYTES + 1, None)).is_err());
        assert!(validate_detail_block(&list(9, 456, None)).is_err());
        assert!(validate_detail_block(&list(8, 512, None)).is_ok());
        assert!(
            validate_detail_block(&list(
                1,
                1,
                Some("t".repeat(MAX_DETAIL_LIST_TITLE_BYTES + 1))
            ))
            .is_err()
        );
        assert!(validate_detail_block(&list(1, 1, Some("   ".into()))).is_err());

        let copyable = |label: String, text_len: usize| DetailBlock::Copyable {
            label,
            text: "c".repeat(text_len),
        };
        assert!(validate_detail_block(&copyable("L".repeat(64), MAX_DETAIL_VALUE_BYTES)).is_ok());
        assert!(validate_detail_block(&copyable("L".repeat(65), 1)).is_err());
        assert!(validate_detail_block(&copyable("L".into(), MAX_DETAIL_VALUE_BYTES + 1)).is_err());
        assert!(validate_detail_block(&copyable("L\n".into(), 1)).is_err());

        let notice = |len: usize| DetailBlock::Notice {
            tone: NoticeTone::Error,
            text: "n".repeat(len),
        };
        assert!(validate_detail_block(&notice(MAX_DETAIL_NOTICE_BYTES)).is_ok());
        assert!(validate_detail_block(&notice(MAX_DETAIL_NOTICE_BYTES + 1)).is_err());
    }

    #[test]
    fn enforces_action_label_kind_and_size_limits() {
        let spec = |label_chars: usize, label_bytes: usize, value: usize, argument: usize| {
            DynamicActionSpec {
                label: if label_chars > 0 {
                    format!(
                        "{}{}",
                        "a".repeat(label_chars),
                        " ".repeat(label_bytes.saturating_sub(label_chars))
                    )
                } else {
                    "a".repeat(label_bytes)
                },
                action_kind: "copy_text".into(),
                action_value: "v".repeat(value),
                action_argument: "r".repeat(argument),
            }
        };
        assert!(validate_dynamic_action_spec(&spec(1, 1, 0, 0)).is_ok());
        assert!(
            validate_dynamic_action_spec(&spec(
                MAX_DYNAMIC_ACTION_LABEL_CHARS,
                MAX_DYNAMIC_ACTION_LABEL_CHARS,
                0,
                0
            ))
            .is_ok()
        );
        assert!(
            validate_dynamic_action_spec(&spec(
                MAX_DYNAMIC_ACTION_LABEL_CHARS + 1,
                MAX_DYNAMIC_ACTION_LABEL_CHARS + 1,
                0,
                0
            ))
            .is_err()
        );
        assert!(
            validate_dynamic_action_spec(&spec(1, MAX_DYNAMIC_ACTION_LABEL_BYTES + 1, 0, 0))
                .is_err()
        );
        assert!(
            validate_dynamic_action_spec(&spec(1, 1, MAX_DYNAMIC_ACTION_VALUE_BYTES, 0)).is_ok()
        );
        assert!(
            validate_dynamic_action_spec(&spec(1, 1, MAX_DYNAMIC_ACTION_VALUE_BYTES + 1, 0))
                .is_err()
        );
        assert!(
            validate_dynamic_action_spec(&spec(1, 1, 0, MAX_DYNAMIC_ACTION_ARGUMENT_BYTES)).is_ok()
        );
        assert!(
            validate_dynamic_action_spec(&spec(1, 1, 0, MAX_DYNAMIC_ACTION_ARGUMENT_BYTES + 1))
                .is_err()
        );

        let long_kind_label = DynamicActionSpec {
            label: "é".repeat(64),
            ..sample_action("copy_text")
        };
        assert_eq!(long_kind_label.label.len(), 128);
        assert!(validate_dynamic_action_spec(&long_kind_label).is_ok());
    }

    #[test]
    fn enforces_detail_title_subtitle_and_total_size() {
        let with_strings = |title_len: usize, subtitle_len: usize| DynamicDetail {
            title: "t".repeat(title_len),
            subtitle: "s".repeat(subtitle_len),
            blocks: Vec::new(),
            actions: Vec::new(),
        };
        assert!(
            validate_detail(&with_strings(
                MAX_DETAIL_TITLE_BYTES,
                MAX_DETAIL_SUBTITLE_BYTES
            ))
            .is_ok()
        );
        assert!(validate_detail(&with_strings(MAX_DETAIL_TITLE_BYTES + 1, 0)).is_err());
        assert!(validate_detail(&with_strings(0, MAX_DETAIL_SUBTITLE_BYTES + 1)).is_err());
        assert!(validate_detail(&with_strings(1, 1).clone_with_title("bad\n\0".into())).is_err());

        let fragments = (MAX_DETAIL_BYTES / MAX_DETAIL_PARAGRAPH_BYTES) + 1;
        let blocks = (0..fragments)
            .map(|_| DetailBlock::Paragraph {
                text: "a".repeat(MAX_DETAIL_PARAGRAPH_BYTES),
            })
            .collect::<Vec<_>>();
        let oversized = DynamicDetail {
            title: String::new(),
            subtitle: String::new(),
            blocks,
            actions: Vec::new(),
        };
        assert!(oversized.encoded_bytes() > MAX_DETAIL_BYTES);
        assert!(validate_detail(&oversized).is_err());

        let exact = DynamicDetail {
            title: String::new(),
            subtitle: String::new(),
            blocks: (0..4)
                .map(|_| DetailBlock::Paragraph {
                    text: "a".repeat(MAX_DETAIL_PARAGRAPH_BYTES),
                })
                .collect(),
            actions: Vec::new(),
        };
        assert_eq!(exact.encoded_bytes(), MAX_DETAIL_BYTES);
        assert!(validate_detail(&exact).is_ok());
    }

    #[test]
    fn encoded_bytes_sums_only_text_fields() {
        let detail = DynamicDetail {
            title: "T".into(),
            subtitle: "Sub".into(),
            blocks: vec![
                DetailBlock::Heading { text: "H".into() },
                DetailBlock::Paragraph { text: "PP".into() },
                DetailBlock::KeyValue {
                    key: "kk".into(),
                    value: "vvv".into(),
                    copyable: true,
                },
                DetailBlock::List {
                    title: Some("List".into()),
                    items: vec!["a".into(), "bb".into()],
                },
                DetailBlock::Copyable {
                    label: "Lbl".into(),
                    text: "text".into(),
                },
                DetailBlock::Notice {
                    tone: NoticeTone::Info,
                    text: "note".into(),
                },
            ],
            actions: vec![DynamicDetailAction {
                spec: DynamicActionSpec {
                    label: "Go".into(),
                    action_kind: "copy_text".into(),
                    action_value: "val".into(),
                    action_argument: "arg".into(),
                },
                primary: true,
            }],
        };
        let expected = "T".len()
            + "Sub".len()
            + "H".len()
            + "PP".len()
            + "kk".len()
            + "vvv".len()
            + "List".len()
            + "a".len()
            + "bb".len()
            + "Lbl".len()
            + "text".len()
            + "note".len()
            + "Go".len()
            + "copy_text".len()
            + "val".len()
            + "arg".len();
        assert_eq!(detail.encoded_bytes(), expected);
    }

    #[test]
    fn validates_query_item_limits_and_totals() {
        assert!(
            validate_query_items(&[item_with(
                Some(sample_detail()),
                vec![sample_action("notify")]
            )])
            .is_ok()
        );
        assert!(
            validate_query_item(&item_with(
                Some(sample_detail()),
                vec![sample_action("notify")]
            ))
            .is_ok()
        );

        let too_many_actions = vec![sample_action("copy_text"); MAX_DYNAMIC_SECONDARY_ACTIONS + 1];
        let err = validate_query_items(&[item_with(None, too_many_actions.clone())]).unwrap_err();
        assert!(err.contains("secondary_actions"), "{err}");
        assert!(validate_query_item(&item_with(None, too_many_actions)).is_err());
        let bad_action = vec![sample_action("bogus")];
        assert!(validate_query_items(&[item_with(None, bad_action)]).is_err());

        let items = (0..=MAX_DETAIL_ITEMS_PER_QUERY)
            .map(|_| item_with(Some(sample_detail()), Vec::new()))
            .collect::<Vec<_>>();
        let err = validate_query_items(&items).unwrap_err();
        assert!(err.contains("items with detail"), "{err}");
        let items = (0..MAX_DETAIL_ITEMS_PER_QUERY)
            .map(|_| item_with(Some(sample_detail()), Vec::new()))
            .collect::<Vec<_>>();
        assert!(validate_query_items(&items).is_ok());

        let large_detail = || DynamicDetail {
            title: String::new(),
            subtitle: String::new(),
            blocks: (0..4)
                .map(|_| DetailBlock::Paragraph {
                    text: "a".repeat(MAX_DETAIL_PARAGRAPH_BYTES),
                })
                .collect(),
            actions: Vec::new(),
        };
        let items = (0..5)
            .map(|_| item_with(Some(large_detail()), Vec::new()))
            .collect::<Vec<_>>();
        // 5 * 16 KiB == 80 KiB > 64 KiB
        let err = validate_query_items(&items).unwrap_err();
        assert!(err.contains("total detail size"), "{err}");

        let items = (0..4)
            .map(|_| item_with(Some(large_detail()), Vec::new()))
            .collect::<Vec<_>>();
        assert!(validate_query_items(&items).is_ok());

        let mut oversized_base = item_with(None, Vec::new());
        oversized_base.title = "t".repeat(257);
        let err = validate_query_items(&[oversized_base.clone()]).unwrap_err();
        assert!(err.contains("exceeding 256"), "{err}");
        assert!(validate_query_item(&oversized_base).is_err());
    }

    impl DynamicDetail {
        fn clone_with_title(&self, title: String) -> Self {
            Self {
                title,
                ..self.clone()
            }
        }
    }
}
