//! Fixed schema for plugin context action arguments.
//!
//! Hosts pass these values through `ActionRequest.argument` as JSON. The
//! encoder is deterministic, dependency-free, and rejects empty or oversized
//! fields before building a payload.

pub const CONTEXT_ACTION_SCHEMA_VERSION: u32 = 1;
pub const MAX_CONTEXT_ACTION_ARGUMENT_BYTES: usize = 8 * 1024;
pub const MAX_CONTEXT_ACTION_ID_BYTES: usize = 48;
pub const MAX_CONTEXT_ACTION_ITEM_KEY_BYTES: usize = 256;
pub const MAX_CONTEXT_ACTION_SOURCE_BYTES: usize = 64;
pub const MAX_CONTEXT_ACTION_PATH_BYTES: usize = 4096;

/// A context action applies to a regular file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextActionTargetKind {
    File,
    Folder,
}

impl ContextActionTargetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "file" => Some(Self::File),
            "folder" => Some(Self::Folder),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextActionTarget {
    pub kind: ContextActionTargetKind,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextActionSelection {
    pub item_key: String,
    pub source: String,
}

/// Payload passed to a plugin as `ActionRequest.argument`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextActionArgument {
    pub schema_version: u32,
    pub action_id: String,
    pub target: ContextActionTarget,
    pub selection: ContextActionSelection,
}

impl ContextActionArgument {
    pub fn new(
        action_id: impl Into<String>,
        target: ContextActionTarget,
        selection: ContextActionSelection,
    ) -> Self {
        Self {
            schema_version: CONTEXT_ACTION_SCHEMA_VERSION,
            action_id: action_id.into(),
            target,
            selection,
        }
    }

    /// Encodes the canonical compact JSON form with stable field ordering:
    /// `schema_version`, `action_id`, `target.kind`, `target.path`,
    /// `selection.item_key`, `selection.source`.
    pub fn encode_json(&self) -> Result<String, String> {
        if self.schema_version != CONTEXT_ACTION_SCHEMA_VERSION {
            return Err(format!(
                "context action schema_version must be {CONTEXT_ACTION_SCHEMA_VERSION}"
            ));
        }
        if !is_valid_context_action_id(&self.action_id) {
            return Err(
                "context action action_id must be a non-empty lowercase ASCII ID (max 48 bytes)"
                    .to_owned(),
            );
        }
        if self.target.path.is_empty() || self.target.path.len() > MAX_CONTEXT_ACTION_PATH_BYTES {
            return Err(format!(
                "context action target.path must be non-empty and at most {MAX_CONTEXT_ACTION_PATH_BYTES} bytes"
            ));
        }
        if self.selection.item_key.is_empty()
            || self.selection.item_key.len() > MAX_CONTEXT_ACTION_ITEM_KEY_BYTES
        {
            return Err(format!(
                "context action selection.item_key must be non-empty and at most {MAX_CONTEXT_ACTION_ITEM_KEY_BYTES} bytes"
            ));
        }
        if !is_valid_context_source(&self.selection.source) {
            return Err(
                "context action selection.source must be a non-empty lowercase ASCII ID (max 64 bytes)"
                    .to_owned(),
            );
        }

        let mut encoded = String::with_capacity(256);
        encoded.push_str("{\"schema_version\":");
        encoded.push_str(&CONTEXT_ACTION_SCHEMA_VERSION.to_string());
        encoded.push_str(",\"action_id\":");
        encode_json_string(&self.action_id, &mut encoded);
        encoded.push_str(",\"target\":{\"kind\":");
        encode_json_string(self.target.kind.as_str(), &mut encoded);
        encoded.push_str(",\"path\":");
        encode_json_string(&self.target.path, &mut encoded);
        encoded.push_str("},\"selection\":{\"item_key\":");
        encode_json_string(&self.selection.item_key, &mut encoded);
        encoded.push_str(",\"source\":");
        encode_json_string(&self.selection.source, &mut encoded);
        encoded.push_str("}}");

        if encoded.len() > MAX_CONTEXT_ACTION_ARGUMENT_BYTES {
            return Err(format!(
                "context action argument exceeds {MAX_CONTEXT_ACTION_ARGUMENT_BYTES} bytes"
            ));
        }
        Ok(encoded)
    }
}

/// Validates a context action ID used by the manifest and argument schema.
pub fn is_valid_context_action_id(action_id: &str) -> bool {
    (1..=MAX_CONTEXT_ACTION_ID_BYTES).contains(&action_id.len())
        && action_id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'_')
        })
}

/// Validates the stable lowercase ASCII host source identifier.
pub fn is_valid_context_source(source: &str) -> bool {
    (1..=MAX_CONTEXT_ACTION_SOURCE_BYTES).contains(&source.len())
        && source.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'_' | b'-' | b':')
        })
}

fn encode_json_string(value: &str, out: &mut String) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            character if character.is_control() => {
                out.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::{
        CONTEXT_ACTION_SCHEMA_VERSION, ContextActionArgument, ContextActionSelection,
        ContextActionTarget, ContextActionTargetKind, MAX_CONTEXT_ACTION_ARGUMENT_BYTES,
        MAX_CONTEXT_ACTION_ITEM_KEY_BYTES, MAX_CONTEXT_ACTION_PATH_BYTES,
        is_valid_context_action_id, is_valid_context_source,
    };

    fn sample(action_id: &str, path: &str, item_key: &str, source: &str) -> ContextActionArgument {
        ContextActionArgument::new(
            action_id,
            ContextActionTarget {
                kind: ContextActionTargetKind::Folder,
                path: path.to_owned(),
            },
            ContextActionSelection {
                item_key: item_key.to_owned(),
                source: source.to_owned(),
            },
        )
    }

    #[test]
    fn encodes_the_stable_schema_vector_with_windows_path() {
        let argument = sample("open_vscode", r"D:\code\pipit", "42", "host.files");
        assert_eq!(argument.schema_version, CONTEXT_ACTION_SCHEMA_VERSION);
        assert_eq!(
            argument.encode_json().unwrap(),
            r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"D:\\code\\pipit"},"selection":{"item_key":"42","source":"host.files"}}"#
        );
    }

    #[test]
    fn encodes_file_target_and_escapes_quotes_controls_and_unicode() {
        let argument = ContextActionArgument::new(
            "reveal_file",
            ContextActionTarget {
                kind: ContextActionTargetKind::File,
                path: "/tmp/项目 \"quoted\"\\line\nnext\t\r\u{08}\u{0c}\u{01}\u{1f}".to_owned(),
            },
            ContextActionSelection {
                item_key: "key \"x\"\\y\n\u{007f}".to_owned(),
                source: "host.files:recent".to_owned(),
            },
        );
        assert_eq!(
            argument.encode_json().unwrap(),
            "{\"schema_version\":1,\"action_id\":\"reveal_file\",\"target\":{\"kind\":\"file\",\"path\":\"/tmp/项目 \\\"quoted\\\"\\\\line\\nnext\\t\\r\\b\\f\\u0001\\u001f\"},\"selection\":{\"item_key\":\"key \\\"x\\\"\\\\y\\n\\u007f\",\"source\":\"host.files:recent\"}}"
        );
    }

    #[test]
    fn field_order_places_schema_before_action_target_and_selection() {
        let json = sample("open", "/tmp/a", "k", "host.files")
            .encode_json()
            .unwrap();
        let expected_order = [
            "\"schema_version\":1",
            "\"action_id\":\"open\"",
            "\"target\":{\"kind\":\"folder\",\"path\":\"/tmp/a\"}",
            "\"selection\":{\"item_key\":\"k\",\"source\":\"host.files\"}",
        ];
        let mut cursor = 0;
        for field in expected_order {
            let position = json[cursor..]
                .find(field)
                .unwrap_or_else(|| panic!("missing field {field} in {json}"))
                + cursor;
            assert!(position >= cursor);
            cursor = position + field.len();
        }
        assert_eq!(&json[cursor..], "}");
    }

    #[test]
    fn rejects_empty_invalid_or_oversized_fields() {
        for bad_id in ["", "Open", "bad id", "bad/id", &"a".repeat(49)] {
            let error = sample(bad_id, "/tmp/a", "k", "host.files")
                .encode_json()
                .unwrap_err();
            assert!(error.contains("action_id"), "{error}");
        }
        assert!(is_valid_context_action_id("open_vscode"));
        assert!(!is_valid_context_action_id("open-vscode!"));

        let mut wrong_version = sample("open", "/tmp/a", "k", "host.files");
        wrong_version.schema_version = 2;
        assert!(wrong_version.encode_json().is_err());

        for bad_key in [
            String::new(),
            "k".repeat(MAX_CONTEXT_ACTION_ITEM_KEY_BYTES + 1),
        ] {
            let error = sample("open", "/tmp/a", &bad_key, "host.files")
                .encode_json()
                .unwrap_err();
            assert!(error.contains("item_key"), "{error}");
        }
        for bad_source in [
            "",
            "host files",
            "host/files",
            "host.files\n",
            "Host.Files",
            "主机",
            &"s".repeat(65),
        ] {
            let error = sample("open", "/tmp/a", "k", bad_source)
                .encode_json()
                .unwrap_err();
            assert!(error.contains("source"), "{error}");
        }
        assert!(is_valid_context_source("host.files:recent"));
        assert!(!is_valid_context_source("host files"));
        assert!(!is_valid_context_source("主机"));

        for bad_path in [String::new(), "p".repeat(MAX_CONTEXT_ACTION_PATH_BYTES + 1)] {
            let error = sample("open", &bad_path, "k", "host.files")
                .encode_json()
                .unwrap_err();
            assert!(error.contains("target.path"), "{error}");
        }
    }

    #[test]
    fn rejects_encoded_payloads_over_the_total_limit() {
        let escaped_path = "\u{01}".repeat(MAX_CONTEXT_ACTION_PATH_BYTES);
        let error = sample("open", &escaped_path, "k", "host.files")
            .encode_json()
            .unwrap_err();
        assert!(error.contains(&MAX_CONTEXT_ACTION_ARGUMENT_BYTES.to_string()));
    }
}
