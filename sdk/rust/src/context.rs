//! Fixed schema for plugin context action arguments.
//!
//! Mirrors the host contract without depending on host crates or a JSON
//! library. Hosts pass these values through `ActionRequest.argument` as JSON.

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
            return Err(format!(
                "context action action_id must be a non-empty lowercase ASCII ID (max {MAX_CONTEXT_ACTION_ID_BYTES} bytes)"
            ));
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
            return Err(format!(
                "context action selection.source must be a non-empty lowercase ASCII ID (max {MAX_CONTEXT_ACTION_SOURCE_BYTES} bytes)"
            ));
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

    /// Strictly decodes the fixed schema from JSON.
    ///
    /// Object fields may appear in any order, but missing, unknown, duplicate,
    /// or mistyped fields are rejected, as are trailing content and payloads
    /// that exceed the protocol limits.
    pub fn decode_json(input: &str) -> Result<Self, String> {
        if input.len() > MAX_CONTEXT_ACTION_ARGUMENT_BYTES {
            return Err(format!(
                "context action argument exceeds {MAX_CONTEXT_ACTION_ARGUMENT_BYTES} bytes"
            ));
        }

        let mut parser = Parser::new(input);
        parser.skip_whitespace();
        parser.expect_byte(b'{', "argument")?;

        let mut schema_version = None;
        let mut action_id = None;
        let mut target = None;
        let mut selection = None;

        parser.skip_whitespace();
        if !parser.consume_byte(b'}') {
            loop {
                parser.skip_whitespace();
                let key = parser.parse_string("argument")?;
                parser.skip_whitespace();
                parser.expect_byte(b':', "argument")?;
                parser.skip_whitespace();
                match key.as_str() {
                    "schema_version" => {
                        if schema_version.is_some() {
                            return Err(duplicate_error("schema_version"));
                        }
                        schema_version = Some(parser.parse_schema_version()?);
                    }
                    "action_id" => {
                        if action_id.is_some() {
                            return Err(duplicate_error("action_id"));
                        }
                        action_id = Some(parser.parse_string("action_id")?);
                    }
                    "target" => {
                        if target.is_some() {
                            return Err(duplicate_error("target"));
                        }
                        target = Some(parser.parse_target()?);
                    }
                    "selection" => {
                        if selection.is_some() {
                            return Err(duplicate_error("selection"));
                        }
                        selection = Some(parser.parse_selection()?);
                    }
                    _ => {
                        return Err(parse_error("argument", &format!("unknown field {key:?}")));
                    }
                }

                parser.skip_whitespace();
                if parser.consume_byte(b',') {
                    parser.skip_whitespace();
                    if parser.peek() == Some(b'}') {
                        return Err(parse_error("argument", "trailing comma"));
                    }
                    continue;
                }
                if parser.consume_byte(b'}') {
                    break;
                }
                return Err(parse_error("argument", "expected `,` or `}`"));
            }
        }

        parser.skip_whitespace();
        if parser.pos != input.len() {
            return Err(parse_error(
                "argument",
                "trailing content after JSON object",
            ));
        }

        let schema_version = schema_version.ok_or_else(|| missing_error("schema_version"))?;
        let action_id = action_id.ok_or_else(|| missing_error("action_id"))?;
        let target = target.ok_or_else(|| missing_error("target"))?;
        let selection = selection.ok_or_else(|| missing_error("selection"))?;

        if schema_version != CONTEXT_ACTION_SCHEMA_VERSION {
            return Err(parse_error(
                "schema_version",
                &format!("must be {CONTEXT_ACTION_SCHEMA_VERSION}"),
            ));
        }
        if !is_valid_context_action_id(&action_id) {
            return Err(parse_error(
                "action_id",
                &format!(
                    "must be a non-empty lowercase ASCII ID (max {MAX_CONTEXT_ACTION_ID_BYTES} bytes)"
                ),
            ));
        }
        if target.path.is_empty() || target.path.len() > MAX_CONTEXT_ACTION_PATH_BYTES {
            return Err(parse_error(
                "target.path",
                &format!("must be non-empty and at most {MAX_CONTEXT_ACTION_PATH_BYTES} bytes"),
            ));
        }
        if selection.item_key.is_empty()
            || selection.item_key.len() > MAX_CONTEXT_ACTION_ITEM_KEY_BYTES
        {
            return Err(parse_error(
                "selection.item_key",
                &format!("must be non-empty and at most {MAX_CONTEXT_ACTION_ITEM_KEY_BYTES} bytes"),
            ));
        }
        if !is_valid_context_source(&selection.source) {
            return Err(parse_error(
                "selection.source",
                &format!(
                    "must be a non-empty lowercase ASCII ID (max {MAX_CONTEXT_ACTION_SOURCE_BYTES} bytes)"
                ),
            ));
        }

        Ok(Self {
            schema_version,
            action_id,
            target,
            selection,
        })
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

fn parse_error(field: &str, message: &str) -> String {
    format!("context action {field}: {message}")
}

fn missing_error(field: &str) -> String {
    parse_error(field, "missing required field")
}

fn duplicate_error(field: &str) -> String {
    parse_error(field, "duplicate field")
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn consume_byte(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_byte(&mut self, expected: u8, field: &str) -> Result<(), String> {
        if self.consume_byte(expected) {
            Ok(())
        } else {
            Err(parse_error(
                field,
                &format!("expected `{}`", expected as char),
            ))
        }
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn parse_schema_version(&mut self) -> Result<u32, String> {
        let start = self.pos;
        let bytes = self.input.as_bytes();
        if matches!(bytes.get(self.pos), Some(b'-')) {
            self.pos += 1;
        }
        match bytes.get(self.pos) {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(parse_error("schema_version", "expected JSON integer 1")),
        }
        if matches!(bytes.get(self.pos), Some(b'.' | b'e' | b'E')) {
            return Err(parse_error("schema_version", "must be JSON integer 1"));
        }
        if &self.input[start..self.pos] != "1" {
            return Err(parse_error(
                "schema_version",
                &format!("must be {CONTEXT_ACTION_SCHEMA_VERSION}"),
            ));
        }
        Ok(CONTEXT_ACTION_SCHEMA_VERSION)
    }

    fn parse_string(&mut self, field: &str) -> Result<String, String> {
        if !self.consume_byte(b'"') {
            return Err(parse_error(field, "expected JSON string"));
        }
        let mut out = String::new();
        let bytes = self.input.as_bytes();
        loop {
            let Some(&byte) = bytes.get(self.pos) else {
                return Err(parse_error(field, "unterminated string"));
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(&escape) = bytes.get(self.pos) else {
                        return Err(parse_error(field, "unterminated escape sequence"));
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4(field)?;
                            let scalar = if (0xD800..=0xDBFF).contains(&first) {
                                if bytes.get(self.pos) != Some(&b'\\')
                                    || bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return Err(parse_error(
                                        field,
                                        "high surrogate must be followed by a low surrogate",
                                    ));
                                }
                                self.pos += 2;
                                let second = self.parse_hex4(field)?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(parse_error(field, "invalid low surrogate"));
                                }
                                0x10000
                                    + (((u32::from(first) - 0xD800) << 10)
                                        | (u32::from(second) - 0xDC00))
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(parse_error(field, "unexpected low surrogate"));
                            } else {
                                u32::from(first)
                            };
                            let character = char::from_u32(scalar)
                                .ok_or_else(|| parse_error(field, "invalid Unicode escape"))?;
                            out.push(character);
                        }
                        _ => return Err(parse_error(field, "invalid escape sequence")),
                    }
                }
                0x00..=0x1F => return Err(parse_error(field, "unescaped control character")),
                0x20..=0x7F => {
                    out.push(byte as char);
                    self.pos += 1;
                }
                _ => {
                    let character = self.input[self.pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| parse_error(field, "invalid UTF-8"))?;
                    out.push(character);
                    self.pos += character.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self, field: &str) -> Result<u16, String> {
        let mut value = 0u16;
        for _ in 0..4 {
            let Some(&byte) = self.input.as_bytes().get(self.pos) else {
                return Err(parse_error(field, "incomplete Unicode escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(parse_error(field, "invalid Unicode escape digit")),
            };
            value = (value << 4) | u16::from(digit);
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_target(&mut self) -> Result<ContextActionTarget, String> {
        self.expect_byte(b'{', "target")?;
        let mut kind = None;
        let mut path = None;

        self.skip_whitespace();
        if !self.consume_byte(b'}') {
            loop {
                self.skip_whitespace();
                let key = self.parse_string("target")?;
                self.skip_whitespace();
                self.expect_byte(b':', "target")?;
                self.skip_whitespace();
                match key.as_str() {
                    "kind" => {
                        if kind.is_some() {
                            return Err(duplicate_error("target.kind"));
                        }
                        let raw = self.parse_string("target.kind")?;
                        kind = Some(match raw.as_str() {
                            "file" => ContextActionTargetKind::File,
                            "folder" => ContextActionTargetKind::Folder,
                            _ => {
                                return Err(parse_error(
                                    "target.kind",
                                    "must be \"file\" or \"folder\"",
                                ));
                            }
                        });
                    }
                    "path" => {
                        if path.is_some() {
                            return Err(duplicate_error("target.path"));
                        }
                        path = Some(self.parse_string("target.path")?);
                    }
                    _ => {
                        return Err(parse_error("target", &format!("unknown field {key:?}")));
                    }
                }

                self.skip_whitespace();
                if self.consume_byte(b',') {
                    self.skip_whitespace();
                    if self.peek() == Some(b'}') {
                        return Err(parse_error("target", "trailing comma"));
                    }
                    continue;
                }
                if self.consume_byte(b'}') {
                    break;
                }
                return Err(parse_error("target", "expected `,` or `}`"));
            }
        }

        let kind = kind.ok_or_else(|| missing_error("target.kind"))?;
        let path = path.ok_or_else(|| missing_error("target.path"))?;
        Ok(ContextActionTarget { kind, path })
    }

    fn parse_selection(&mut self) -> Result<ContextActionSelection, String> {
        self.expect_byte(b'{', "selection")?;
        let mut item_key = None;
        let mut source = None;

        self.skip_whitespace();
        if !self.consume_byte(b'}') {
            loop {
                self.skip_whitespace();
                let key = self.parse_string("selection")?;
                self.skip_whitespace();
                self.expect_byte(b':', "selection")?;
                self.skip_whitespace();
                match key.as_str() {
                    "item_key" => {
                        if item_key.is_some() {
                            return Err(duplicate_error("selection.item_key"));
                        }
                        item_key = Some(self.parse_string("selection.item_key")?);
                    }
                    "source" => {
                        if source.is_some() {
                            return Err(duplicate_error("selection.source"));
                        }
                        source = Some(self.parse_string("selection.source")?);
                    }
                    _ => {
                        return Err(parse_error("selection", &format!("unknown field {key:?}")));
                    }
                }

                self.skip_whitespace();
                if self.consume_byte(b',') {
                    self.skip_whitespace();
                    if self.peek() == Some(b'}') {
                        return Err(parse_error("selection", "trailing comma"));
                    }
                    continue;
                }
                if self.consume_byte(b'}') {
                    break;
                }
                return Err(parse_error("selection", "expected `,` or `}`"));
            }
        }

        let item_key = item_key.ok_or_else(|| missing_error("selection.item_key"))?;
        let source = source.ok_or_else(|| missing_error("selection.source"))?;
        Ok(ContextActionSelection { item_key, source })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONTEXT_ACTION_SCHEMA_VERSION, ContextActionArgument, ContextActionSelection,
        ContextActionTarget, ContextActionTargetKind, MAX_CONTEXT_ACTION_ARGUMENT_BYTES,
        MAX_CONTEXT_ACTION_ID_BYTES, MAX_CONTEXT_ACTION_ITEM_KEY_BYTES,
        MAX_CONTEXT_ACTION_PATH_BYTES, MAX_CONTEXT_ACTION_SOURCE_BYTES, is_valid_context_action_id,
        is_valid_context_source,
    };

    const STABLE_VECTOR: &str = r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"D:\\code\\pipit"},"selection":{"item_key":"42","source":"host.files"}}"#;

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

    fn assert_decode_err(json: &str, needle: &str) {
        let error =
            ContextActionArgument::decode_json(json).expect_err("payload should be rejected");
        assert!(
            error
                .to_ascii_lowercase()
                .contains(&needle.to_ascii_lowercase()),
            "expected {needle:?} in {error:?} for {json}"
        );
    }

    fn quote_json(value: &str) -> String {
        let mut out = String::new();
        super::encode_json_string(value, &mut out);
        out
    }

    fn json_with_action_id(action_id_json: &str) -> String {
        format!(
            r#"{{"schema_version":1,"action_id":{action_id_json},"target":{{"kind":"file","path":"/tmp/a"}},"selection":{{"item_key":"k","source":"host.files"}}}}"#
        )
    }

    fn json_with_path(path_json: &str) -> String {
        format!(
            r#"{{"schema_version":1,"action_id":"open","target":{{"kind":"file","path":{path_json}}},"selection":{{"item_key":"k","source":"host.files"}}}}"#
        )
    }

    fn json_with_item_key(item_key_json: &str) -> String {
        format!(
            r#"{{"schema_version":1,"action_id":"open","target":{{"kind":"file","path":"/tmp/a"}},"selection":{{"item_key":{item_key_json},"source":"host.files"}}}}"#
        )
    }

    fn json_with_source(source_json: &str) -> String {
        format!(
            r#"{{"schema_version":1,"action_id":"open","target":{{"kind":"file","path":"/tmp/a"}},"selection":{{"item_key":"k","source":{source_json}}}}}"#
        )
    }

    #[test]
    fn decodes_and_reencodes_the_stable_schema_vector() {
        let argument =
            ContextActionArgument::decode_json(STABLE_VECTOR).expect("decode stable vector");
        assert_eq!(argument.schema_version, CONTEXT_ACTION_SCHEMA_VERSION);
        assert_eq!(argument.action_id, "open_vscode");
        assert_eq!(argument.target.kind, ContextActionTargetKind::Folder);
        assert_eq!(argument.target.path, r"D:\code\pipit");
        assert_eq!(argument.selection.item_key, "42");
        assert_eq!(argument.selection.source, "host.files");
        assert_eq!(argument.encode_json().expect("encode"), STABLE_VECTOR);
    }

    #[test]
    fn decodes_reordered_fields_whitespace_and_json_escapes() {
        let json = r#"
            {
              "selection" : {
                "source" : "host.files:recent",
                "item_key" : "key \"x\"\\y\/\n\u007f\u4e2d"
              },
              "target" : {
                "path" : "/tmp/项目 \"quoted\"\\line\nnext\t\r\b\f\u0001\u001f\/",
                "kind" : "file"
              },
              "action_id" : "reveal_file",
              "schema_version" : 1
            }
        "#;
        let argument = ContextActionArgument::decode_json(json).expect("decode escaped payload");
        assert_eq!(argument.target.kind, ContextActionTargetKind::File);
        assert_eq!(
            argument.target.path,
            "/tmp/项目 \"quoted\"\\line\nnext\t\r\u{08}\u{0c}\u{01}\u{1f}/"
        );
        assert_eq!(argument.selection.item_key, "key \"x\"\\y/\n\u{007f}中");
        assert_eq!(argument.selection.source, "host.files:recent");
    }

    #[test]
    fn decodes_unicode_escapes_and_surrogate_pairs() {
        let json = r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"C:\\\u4e2d\\\uD83D\uDE00"},"selection":{"item_key":"\uD83d\uDE00","source":"host.files"}}"#;
        let argument =
            ContextActionArgument::decode_json(json).expect("decode unicode escape payload");
        assert_eq!(argument.target.path, "C:\\中\\😀");
        assert_eq!(argument.selection.item_key, "😀");
    }

    #[test]
    fn decodes_unicode_escaped_field_names() {
        let json = r#"{"schema\u005fversion":1,"action\u005fid":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#;
        let argument =
            ContextActionArgument::decode_json(json).expect("decode escaped field names");
        assert_eq!(
            argument,
            ContextActionArgument::new(
                "open",
                ContextActionTarget {
                    kind: ContextActionTargetKind::File,
                    path: "/tmp/a".to_owned(),
                },
                ContextActionSelection {
                    item_key: "k".to_owned(),
                    source: "host.files".to_owned(),
                },
            )
        );
    }

    #[test]
    fn target_kind_uses_stable_strings_and_parsing() {
        assert_eq!(ContextActionTargetKind::File.as_str(), "file");
        assert_eq!(ContextActionTargetKind::Folder.as_str(), "folder");
        assert_eq!(
            ContextActionTargetKind::parse("file"),
            Some(ContextActionTargetKind::File)
        );
        assert_eq!(
            ContextActionTargetKind::parse(" Folder "),
            Some(ContextActionTargetKind::Folder)
        );
        assert_eq!(
            ContextActionTargetKind::parse("FOLDER"),
            Some(ContextActionTargetKind::Folder)
        );
        assert_eq!(ContextActionTargetKind::parse("directory"), None);
    }

    #[test]
    fn rejects_wrong_or_mistyped_schema_versions() {
        for bad in ["0", "2", "1.0", "1e0", "\"1\"", "null", "true", "-1"] {
            let json =
                STABLE_VECTOR.replace("\"schema_version\":1", &format!("\"schema_version\":{bad}"));
            assert_decode_err(&json, "schema_version");
        }
    }

    #[test]
    fn rejects_missing_fields_at_every_level() {
        let cases = [
            (
                r#"{"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/a"},"selection":{"item_key":"42","source":"host.files"}}"#,
                "schema_version",
            ),
            (
                r#"{"schema_version":1,"target":{"kind":"folder","path":"/tmp/a"},"selection":{"item_key":"42","source":"host.files"}}"#,
                "action_id",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","selection":{"item_key":"42","source":"host.files"}}"#,
                "target",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/a"}}"#,
                "selection",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"path":"/tmp/a"},"selection":{"item_key":"42","source":"host.files"}}"#,
                "target.kind",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder"},"selection":{"item_key":"42","source":"host.files"}}"#,
                "target.path",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/a"},"selection":{"source":"host.files"}}"#,
                "selection.item_key",
            ),
            (
                r#"{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"/tmp/a"},"selection":{"item_key":"42"}}"#,
                "selection.source",
            ),
        ];
        for (json, field) in cases {
            assert_decode_err(json, field);
        }
        assert_decode_err("{}", "schema_version");
    }

    #[test]
    fn rejects_unknown_and_duplicate_fields_at_every_level() {
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","extra":1,"target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
            "unknown field",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a","extra":1},"selection":{"item_key":"k","source":"host.files"}}"#,
            "unknown field",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files","extra":1}}"#,
            "unknown field",
        );

        let duplicate_cases = [
            (
                r#"{"schema_version":1,"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "schema_version",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "action_id",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"target":{"kind":"file","path":"/tmp/b"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "selection",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.kind",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.path",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","item_key":"k","source":"host.files"}}"#,
                "selection.item_key",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files","source":"host.files"}}"#,
                "selection.source",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","action\u005fid":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "duplicate",
            ),
        ];
        for (json, field) in duplicate_cases {
            assert_decode_err(json, field);
        }
    }

    #[test]
    fn rejects_wrong_types_and_invalid_target_kinds() {
        let cases = [
            (
                r#"{"schema_version":"1","action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "schema_version",
            ),
            (
                r#"{"schema_version":1,"action_id":42,"target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "action_id",
            ),
            (
                r#"{"schema_version":1,"action_id":["open"],"target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "action_id",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":[],"selection":{"item_key":"k","source":"host.files"}}"#,
                "target",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":null,"selection":{"item_key":"k","source":"host.files"}}"#,
                "target",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":1,"path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.kind",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":false},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.path",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":"x"}"#,
                "selection",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":1,"source":"host.files"}}"#,
                "selection.item_key",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":[]}}"#,
                "selection.source",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"directory","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.kind",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":"FILE","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.kind",
            ),
            (
                r#"{"schema_version":1,"action_id":"open","target":{"kind":" file ","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
                "target.kind",
            ),
        ];
        for (json, field) in cases {
            assert_decode_err(json, field);
        }
    }

    #[test]
    fn rejects_trailing_data_and_malformed_syntax() {
        assert_decode_err(&format!("{STABLE_VECTOR}x"), "trailing content");
        assert_decode_err(&format!("{STABLE_VECTOR}{{}}"), "trailing content");
        assert_decode_err(&format!("{STABLE_VECTOR} true"), "trailing content");
        assert_decode_err(&format!("{STABLE_VECTOR} }}"), "trailing content");
        assert_decode_err("", "argument");
        assert_decode_err("   ", "argument");
        assert_decode_err("[]", "argument");
        assert_decode_err(
            "{schema_version:1,\"action_id\":\"open\",\"target\":{\"kind\":\"file\",\"path\":\"/tmp/a\"},\"selection\":{\"item_key\":\"k\",\"source\":\"host.files\"}}",
            "argument",
        );
        assert_decode_err(
            r#"{"schema_version" 1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
            "argument",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file" "path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"}}"#,
            "target",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a",},"selection":{"item_key":"k","source":"host.files"}}"#,
            "trailing comma",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files",}}"#,
            "trailing comma",
        );
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"},"selection":{"item_key":"k","source":"host.files"},}"#,
            "trailing comma",
        );
        assert_decode_err(&format!("\u{feff}{STABLE_VECTOR}"), "argument");
    }

    #[test]
    fn rejects_malformed_strings_escapes_and_surrogates() {
        assert_decode_err(
            &json_with_path("\"/tmp/a\nb\""),
            "unescaped control character",
        );
        assert_decode_err(&json_with_path("\"/tmp/a\\qb\""), "invalid escape");
        assert_decode_err(&json_with_path("\"/tmp/a\\u12G4\""), "Unicode escape");
        assert_decode_err(&json_with_path("\"/tmp/a\\u12\""), "Unicode escape");
        assert_decode_err(
            r#"{"schema_version":1,"action_id":"open","target":{"kind":"file","path":"/tmp/a"#,
            "unterminated string",
        );
        assert_decode_err(
            "{\"schema_version\":1,\"action_id\":\"open\",\"target\":{\"kind\":\"file\",\"path\":\"/tmp/a\\",
            "unterminated escape sequence",
        );
        assert_decode_err(
            &json_with_path(r#""\uD83D""#),
            "high surrogate must be followed",
        );
        assert_decode_err(&json_with_path(r#""\uDE00""#), "unexpected low surrogate");
        assert_decode_err(
            &json_with_path(r#""\uD83D\u0041""#),
            "invalid low surrogate",
        );
        assert_decode_err(
            &json_with_path(r#""\uD83Dx""#),
            "high surrogate must be followed",
        );
    }

    #[test]
    fn rejects_invalid_and_oversized_action_ids() {
        for bad in ["", "Open", "bad id", "bad/id", "主机", "open!"] {
            assert_decode_err(&json_with_action_id(&quote_json(bad)), "action_id");
        }
        let too_long = "a".repeat(MAX_CONTEXT_ACTION_ID_BYTES + 1);
        assert_decode_err(&json_with_action_id(&quote_json(&too_long)), "action_id");

        let max = "a".repeat(MAX_CONTEXT_ACTION_ID_BYTES);
        assert!(
            ContextActionArgument::decode_json(&json_with_action_id(&quote_json(&max))).is_ok()
        );
        assert!(is_valid_context_action_id("open.vscode-1_2"));
        assert!(!is_valid_context_action_id(""));
        assert!(!is_valid_context_action_id("open-vscode!"));
    }

    #[test]
    fn rejects_invalid_and_oversized_sources() {
        for bad in [
            "",
            "host files",
            "host/files",
            "host.files\n",
            "Host.Files",
            "主机",
        ] {
            assert_decode_err(&json_with_source(&quote_json(bad)), "selection.source");
        }
        let too_long = "s".repeat(MAX_CONTEXT_ACTION_SOURCE_BYTES + 1);
        assert_decode_err(
            &json_with_source(&quote_json(&too_long)),
            "selection.source",
        );

        let max = "s".repeat(MAX_CONTEXT_ACTION_SOURCE_BYTES);
        assert!(ContextActionArgument::decode_json(&json_with_source(&quote_json(&max))).is_ok());
        assert!(is_valid_context_source("host.files:recent"));
        assert!(!is_valid_context_source("host files"));
        assert!(!is_valid_context_source("主机"));
    }

    #[test]
    fn rejects_invalid_and_oversized_paths_and_item_keys() {
        assert_decode_err(&json_with_path("\"\""), "target.path");
        let long_path = "p".repeat(MAX_CONTEXT_ACTION_PATH_BYTES + 1);
        assert_decode_err(&json_with_path(&quote_json(&long_path)), "target.path");
        let multibyte_path = "中".repeat(MAX_CONTEXT_ACTION_PATH_BYTES / 3 + 1);
        assert!(multibyte_path.len() > MAX_CONTEXT_ACTION_PATH_BYTES);
        assert_decode_err(&json_with_path(&quote_json(&multibyte_path)), "target.path");

        let max_path = "p".repeat(MAX_CONTEXT_ACTION_PATH_BYTES);
        assert!(
            ContextActionArgument::decode_json(&json_with_path(&quote_json(&max_path))).is_ok()
        );

        assert_decode_err(&json_with_item_key("\"\""), "selection.item_key");
        let long_key = "k".repeat(MAX_CONTEXT_ACTION_ITEM_KEY_BYTES + 1);
        assert_decode_err(
            &json_with_item_key(&quote_json(&long_key)),
            "selection.item_key",
        );
        let max_key = "k".repeat(MAX_CONTEXT_ACTION_ITEM_KEY_BYTES);
        assert!(
            ContextActionArgument::decode_json(&json_with_item_key(&quote_json(&max_key))).is_ok()
        );
    }

    #[test]
    fn enforces_the_total_input_limit() {
        let exact = format!(
            "{STABLE_VECTOR}{}",
            " ".repeat(MAX_CONTEXT_ACTION_ARGUMENT_BYTES - STABLE_VECTOR.len())
        );
        assert_eq!(exact.len(), MAX_CONTEXT_ACTION_ARGUMENT_BYTES);
        assert!(ContextActionArgument::decode_json(&exact).is_ok());

        let over = format!("{exact} ");
        assert_decode_err(&over, &MAX_CONTEXT_ACTION_ARGUMENT_BYTES.to_string());

        let giant_path = "p".repeat(MAX_CONTEXT_ACTION_ARGUMENT_BYTES);
        let json = json_with_path(&quote_json(&giant_path));
        assert_decode_err(&json, &MAX_CONTEXT_ACTION_ARGUMENT_BYTES.to_string());
    }

    #[test]
    fn encodes_the_stable_schema_vector_and_protocol_escapes() {
        assert_eq!(
            sample("open_vscode", r"D:\code\pipit", "42", "host.files")
                .encode_json()
                .unwrap(),
            STABLE_VECTOR
        );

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
        let encoded = argument.encode_json().unwrap();
        assert_eq!(
            encoded,
            "{\"schema_version\":1,\"action_id\":\"reveal_file\",\"target\":{\"kind\":\"file\",\"path\":\"/tmp/项目 \\\"quoted\\\"\\\\line\\nnext\\t\\r\\b\\f\\u0001\\u001f\"},\"selection\":{\"item_key\":\"key \\\"x\\\"\\\\y\\n\\u007f\",\"source\":\"host.files:recent\"}}"
        );
        assert_eq!(
            ContextActionArgument::decode_json(&encoded).unwrap(),
            argument
        );
    }

    #[test]
    fn encode_rejects_invalid_fields_and_oversized_payloads() {
        for bad_id in ["", "Open", "bad id", "bad/id", &"a".repeat(49)] {
            let error = sample(bad_id, "/tmp/a", "k", "host.files")
                .encode_json()
                .unwrap_err();
            assert!(error.contains("action_id"), "{error}");
        }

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
        for bad_source in ["", "host files", "host/files", "Host.Files", "主机"] {
            let error = sample("open", "/tmp/a", "k", bad_source)
                .encode_json()
                .unwrap_err();
            assert!(error.contains("source"), "{error}");
        }
        for bad_path in [String::new(), "p".repeat(MAX_CONTEXT_ACTION_PATH_BYTES + 1)] {
            let error = sample("open", &bad_path, "k", "host.files")
                .encode_json()
                .unwrap_err();
            assert!(error.contains("target.path"), "{error}");
        }

        let escaped_path = "\u{01}".repeat(MAX_CONTEXT_ACTION_PATH_BYTES);
        let error = sample("open", &escaped_path, "k", "host.files")
            .encode_json()
            .unwrap_err();
        assert!(
            error.contains(&MAX_CONTEXT_ACTION_ARGUMENT_BYTES.to_string()),
            "{error}"
        );
    }
}
