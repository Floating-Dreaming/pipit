//! Bounded JSON and text-diff helpers shared by the host and plugin packages.

pub const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_JSON_DEPTH: usize = 48;
const MAX_DIFF_LINES: usize = 600;
const DIFF_CONTEXT_LINES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffTone {
    Context,
    Added,
    Removed,
    Meta,
    Hunk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub marker: &'static str,
    pub content: String,
    pub text: String,
    pub tone: DiffTone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffResult {
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
    pub text: String,
}

pub fn json_format(input: &str, minify: bool) -> Result<String, String> {
    validate_input(input)?;
    let mut parser = JsonParser {
        source: input,
        position: 0,
        depth: 0,
    };
    let mut output = String::with_capacity(input.len() + input.len() / 4);
    parser.skip_whitespace();
    if parser.is_end() {
        return Err("输入为空，请粘贴 JSON 内容".to_owned());
    }
    parser.parse_value(&mut output, minify)?;
    parser.skip_whitespace();
    if !parser.is_end() {
        return Err(parser.error("JSON 末尾存在多余内容"));
    }
    Ok(output)
}

pub fn json_validate(input: &str) -> Result<String, String> {
    let compact = json_format(input, true)?;
    Ok(format!(
        "JSON 校验通过 · 输入 {} 字节 · 压缩后 {} 字节",
        input.len(),
        compact.len()
    ))
}

pub fn load_text_file(path: &std::path::Path) -> Result<String, String> {
    let metadata = std::fs::metadata(path).map_err(|error| format!("无法读取文件信息：{error}"))?;
    if metadata.len() > MAX_INPUT_BYTES as u64 {
        return Err(format!(
            "文件超过 {} KiB 上限，请选择更小的文本文件",
            MAX_INPUT_BYTES / 1024
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("无法读取文件：{error}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本".to_owned())?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

pub fn json_escape(input: &str) -> Result<String, String> {
    validate_input(input)?;
    let mut output = String::with_capacity(input.len() + 16);
    for character in input.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            character if character.is_control() => {
                let code = character as u32;
                output.push_str(&format!("\\u{code:04x}"));
            }
            character => output.push(character),
        }
    }
    Ok(output)
}

pub fn json_unescape(input: &str) -> Result<String, String> {
    validate_input(input)?;
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        let Some(escaped) = chars.next() else {
            return Err("转义序列在末尾不完整".to_owned());
        };
        match escaped {
            '"' => output.push('"'),
            '\\' => output.push('\\'),
            '/' => output.push('/'),
            'b' => output.push('\u{0008}'),
            'f' => output.push('\u{000c}'),
            'n' => output.push('\n'),
            'r' => output.push('\r'),
            't' => output.push('\t'),
            'u' => {
                let first = parse_hex_escape(&mut chars)?;
                let value = if (0xD800..=0xDBFF).contains(&first) {
                    if chars.next() != Some('\\') || chars.next() != Some('u') {
                        return Err("UTF-16 代理对不完整".to_owned());
                    }
                    let second = parse_hex_escape(&mut chars)?;
                    if !(0xDC00..=0xDFFF).contains(&second) {
                        return Err("UTF-16 低代理项无效".to_owned());
                    }
                    0x10000 + (((first - 0xD800) as u32) << 10) + (second - 0xDC00) as u32
                } else if (0xDC00..=0xDFFF).contains(&first) {
                    return Err("出现孤立的 UTF-16 低代理项".to_owned());
                } else {
                    u32::from(first)
                };
                let Some(decoded) = char::from_u32(value) else {
                    return Err("Unicode 转义值非法".to_owned());
                };
                output.push(decoded);
            }
            other => return Err(format!("不支持的转义序列：\\{other}")),
        }
    }
    Ok(output)
}

fn parse_hex_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<u16, String> {
    let mut value = 0u16;
    for _ in 0..4 {
        let Some(character) = chars.next() else {
            return Err("\\u 转义需要 4 位十六进制数字".to_owned());
        };
        let Some(digit) = character.to_digit(16) else {
            return Err(format!("\\u 转义包含非十六进制字符：{character}"));
        };
        value = (value << 4) | digit as u16;
    }
    Ok(value)
}

pub fn diff_text(left: &str, right: &str) -> Result<DiffResult, String> {
    validate_input(left)?;
    validate_input(right)?;
    let left_lines = split_lines(left);
    let right_lines = split_lines(right);
    if left_lines.len() > MAX_DIFF_LINES || right_lines.len() > MAX_DIFF_LINES {
        return Err(format!(
            "单侧文本最多支持 {MAX_DIFF_LINES} 行（当前 {} / {} 行）",
            left_lines.len(),
            right_lines.len()
        ));
    }

    let left_len = left_lines.len();
    let right_len = right_lines.len();
    let columns = right_len + 1;
    let mut lcs = vec![0u32; (left_len + 1) * columns];
    for left_index in (0..left_len).rev() {
        for right_index in (0..right_len).rev() {
            lcs[left_index * columns + right_index] =
                if left_lines[left_index] == right_lines[right_index] {
                    lcs[(left_index + 1) * columns + right_index + 1] + 1
                } else {
                    lcs[(left_index + 1) * columns + right_index]
                        .max(lcs[left_index * columns + right_index + 1])
                };
        }
    }

    let mut raw_ops: Vec<DiffLine> = Vec::with_capacity(left_len + right_len);
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut left_index = 0usize;
    let mut right_index = 0usize;
    while left_index < left_len || right_index < right_len {
        if left_index < left_len
            && right_index < right_len
            && left_lines[left_index] == right_lines[right_index]
        {
            let content = left_lines[left_index];
            raw_ops.push(DiffLine {
                old_line: Some(left_index + 1),
                new_line: Some(right_index + 1),
                marker: " ",
                content: content.to_owned(),
                text: format!(" {content}"),
                tone: DiffTone::Context,
            });
            left_index += 1;
            right_index += 1;
        } else if left_index < left_len
            && (right_index == right_len
                || lcs[(left_index + 1) * columns + right_index]
                    >= lcs[left_index * columns + right_index + 1])
        {
            // Emit deletions before insertions within each changed block, matching `git diff`.
            let content = left_lines[left_index];
            raw_ops.push(DiffLine {
                old_line: Some(left_index + 1),
                new_line: None,
                marker: "-",
                content: content.to_owned(),
                text: format!("-{content}"),
                tone: DiffTone::Removed,
            });
            removed += 1;
            left_index += 1;
        } else {
            let content = right_lines[right_index];
            raw_ops.push(DiffLine {
                old_line: None,
                new_line: Some(right_index + 1),
                marker: "+",
                content: content.to_owned(),
                text: format!("+{content}"),
                tone: DiffTone::Added,
            });
            added += 1;
            right_index += 1;
        }
    }

    if added == 0 && removed == 0 {
        let notice = "两段文本完全一致，无差异".to_owned();
        return Ok(DiffResult {
            lines: vec![DiffLine {
                old_line: None,
                new_line: None,
                marker: "",
                content: notice.clone(),
                text: notice,
                tone: DiffTone::Meta,
            }],
            added: 0,
            removed: 0,
            text: String::new(),
        });
    }

    // Group changed operations into unified `-U3` hunks, merging overlapping/adjacent ranges.
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (index, op) in raw_ops.iter().enumerate() {
        if op.tone == DiffTone::Context {
            continue;
        }
        let start = index.saturating_sub(DIFF_CONTEXT_LINES);
        let end = (index + DIFF_CONTEXT_LINES + 1).min(raw_ops.len());
        if let Some((_, last_end)) = hunks.last_mut()
            && start <= *last_end
        {
            *last_end = (*last_end).max(end);
        } else {
            hunks.push((start, end));
        }
    }

    let mut output_lines = vec![
        DiffLine {
            old_line: None,
            new_line: None,
            marker: "",
            content: "--- a/original".to_owned(),
            text: "--- a/original".to_owned(),
            tone: DiffTone::Meta,
        },
        DiffLine {
            old_line: None,
            new_line: None,
            marker: "",
            content: "+++ b/modified".to_owned(),
            text: "+++ b/modified".to_owned(),
            tone: DiffTone::Meta,
        },
    ];
    for (start, end) in hunks {
        let slice = &raw_ops[start..end];
        let old_count = slice.iter().filter(|op| op.old_line.is_some()).count();
        let new_count = slice.iter().filter(|op| op.new_line.is_some()).count();
        let old_start = if old_count == 0 {
            0
        } else {
            slice.iter().find_map(|op| op.old_line).unwrap_or(1)
        };
        let new_start = if new_count == 0 {
            0
        } else {
            slice.iter().find_map(|op| op.new_line).unwrap_or(1)
        };
        let header = format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@");
        output_lines.push(DiffLine {
            old_line: None,
            new_line: None,
            marker: "@@",
            content: header.clone(),
            text: header,
            tone: DiffTone::Hunk,
        });
        output_lines.extend(slice.iter().cloned());
    }

    let text = output_lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    Ok(DiffResult {
        lines: output_lines,
        added,
        removed,
        text,
    })
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let normalized = text.strip_suffix('\n').unwrap_or(text);
    normalized
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

fn validate_input(input: &str) -> Result<(), String> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(format!(
            "输入超过 {} KiB 上限，请缩小内容后重试",
            MAX_INPUT_BYTES / 1024
        ));
    }
    Ok(())
}

struct JsonParser<'a> {
    source: &'a str,
    position: usize,
    depth: usize,
}

impl JsonParser<'_> {
    fn is_end(&self) -> bool {
        self.position >= self.source.len()
    }

    fn peek(&self) -> Option<char> {
        self.source[self.position..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let character = self.peek()?;
        self.position += character.len_utf8();
        Some(character)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\n' | '\r' | '\t')) {
            self.bump();
        }
    }

    fn parse_value(&mut self, output: &mut String, minify: bool) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(format!("JSON 嵌套层级超过 {MAX_JSON_DEPTH} 层上限"));
        }
        let result = match self.peek() {
            Some('{') => self.parse_object(output, minify),
            Some('[') => self.parse_array(output, minify),
            Some('"') => self.parse_string(output),
            Some('-' | '0'..='9') => self.parse_number(output),
            Some('t') => self.parse_literal(output, "true"),
            Some('f') => self.parse_literal(output, "false"),
            Some('n') => self.parse_literal(output, "null"),
            Some(other) => Err(self.error(&format!("出现意外的字符 `{other}`"))),
            None => Err(self.error("JSON 内容不完整")),
        };
        self.depth -= 1;
        result
    }

    fn parse_object(&mut self, output: &mut String, minify: bool) -> Result<(), String> {
        self.bump();
        output.push('{');
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.bump();
            output.push('}');
            return Ok(());
        }
        let mut first = true;
        loop {
            self.skip_whitespace();
            if !first {
                if self.peek() != Some(',') {
                    return Err(self.error("对象成员之间缺少逗号"));
                }
                output.push(',');
                self.bump();
                self.skip_whitespace();
            }
            first = false;
            if self.peek() != Some('"') {
                return Err(self.error("对象的键必须是双引号字符串"));
            }
            self.write_break(output, minify, 0);
            self.parse_string(output)?;
            self.skip_whitespace();
            if self.peek() != Some(':') {
                return Err(self.error("对象键后缺少冒号"));
            }
            self.bump();
            output.push(':');
            if !minify {
                output.push(' ');
            }
            self.skip_whitespace();
            self.parse_value(output, minify)?;
            self.skip_whitespace();
            match self.peek() {
                Some(',') => continue,
                Some('}') => {
                    self.bump();
                    self.write_break(output, minify, -1);
                    output.push('}');
                    break;
                }
                _ => return Err(self.error("对象成员之间缺少逗号或右花括号")),
            }
        }
        Ok(())
    }

    fn parse_array(&mut self, output: &mut String, minify: bool) -> Result<(), String> {
        self.bump();
        output.push('[');
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.bump();
            output.push(']');
            return Ok(());
        }
        let mut first = true;
        loop {
            self.skip_whitespace();
            if !first {
                if self.peek() != Some(',') {
                    return Err(self.error("数组元素之间缺少逗号"));
                }
                output.push(',');
                self.bump();
                self.skip_whitespace();
            }
            first = false;
            self.write_break(output, minify, 0);
            self.parse_value(output, minify)?;
            self.skip_whitespace();
            match self.peek() {
                Some(',') => continue,
                Some(']') => {
                    self.bump();
                    self.write_break(output, minify, -1);
                    output.push(']');
                    break;
                }
                _ => return Err(self.error("数组元素之间缺少逗号或右方括号")),
            }
        }
        Ok(())
    }

    fn write_break(&self, output: &mut String, minify: bool, depth_delta: isize) {
        if minify {
            return;
        }
        output.push('\n');
        let indent_depth = (self.depth as isize + depth_delta).max(0) as usize;
        for _ in 0..indent_depth {
            output.push_str("  ");
        }
    }

    fn parse_string(&mut self, output: &mut String) -> Result<(), String> {
        let start = self.position;
        if self.bump() != Some('"') {
            return Err(self.error("字符串必须以双引号开始"));
        }
        loop {
            let Some(character) = self.bump() else {
                return Err(self.error("字符串没有闭合"));
            };
            match character {
                '"' => break,
                '\\' => {
                    let Some(escaped) = self.bump() else {
                        return Err(self.error("转义序列不完整"));
                    };
                    match escaped {
                        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => {}
                        'u' => {
                            for _ in 0..4 {
                                let Some(hex) = self.bump() else {
                                    return Err(self.error("\\u 转义需要 4 位十六进制数字"));
                                };
                                if !hex.is_ascii_hexdigit() {
                                    return Err(self.error("\\u 转义包含非十六进制字符"));
                                }
                            }
                        }
                        other => {
                            return Err(self.error(&format!("非法转义序列 `\\{other}`")));
                        }
                    }
                }
                character if character.is_control() => {
                    return Err(self.error("字符串包含未转义的控制字符"));
                }
                _ => {}
            }
        }
        output.push_str(&self.source[start..self.position]);
        Ok(())
    }

    fn parse_number(&mut self, output: &mut String) -> Result<(), String> {
        let start = self.position;
        if self.peek() == Some('-') {
            self.bump();
        }
        match self.peek() {
            Some('0') => {
                self.bump();
                if matches!(self.peek(), Some('0'..='9')) {
                    return Err(self.error("数字不能有前导零"));
                }
            }
            Some('1'..='9') => {
                self.bump();
                while matches!(self.peek(), Some('0'..='9')) {
                    self.bump();
                }
            }
            _ => return Err(self.error("数字格式非法")),
        }
        if self.peek() == Some('.') {
            self.bump();
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error("小数点后至少需要一位数字"));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error("指数部分至少需要一位数字"));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.bump();
            }
        }
        output.push_str(&self.source[start..self.position]);
        Ok(())
    }

    fn parse_literal(&mut self, output: &mut String, literal: &str) -> Result<(), String> {
        let remaining = &self.source[self.position..];
        if !remaining.starts_with(literal) {
            return Err(self.error(&format!("无效字面量，期望 `{literal}`")));
        }
        self.position += literal.len();
        output.push_str(literal);
        Ok(())
    }

    fn error(&self, message: &str) -> String {
        let prefix = &self.source[..self.position.min(self.source.len())];
        let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let column = prefix
            .rsplit_once('\n')
            .map_or(prefix.chars().count() + 1, |(_, tail)| {
                tail.chars().count() + 1
            });
        format!("第 {line} 行第 {column} 列：{message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_minifies_valid_json() {
        let source = r#"{"name":"Pipit","tags":["fast","local"],"meta":{"ok":true,"n":12.5e2}}"#;
        let pretty = json_format(source, false).unwrap();
        assert_eq!(
            pretty,
            "{\n  \"name\": \"Pipit\",\n  \"tags\": [\n    \"fast\",\n    \"local\"\n  ],\n  \"meta\": {\n    \"ok\": true,\n    \"n\": 12.5e2\n  }\n}"
        );
        let compact = json_format(&pretty, true).unwrap();
        assert_eq!(compact, source);
    }

    #[test]
    fn validates_json_and_reports_location() {
        assert!(json_format("", false).is_err());
        assert!(
            json_format("{\"a\": 1,}", false)
                .unwrap_err()
                .contains("第 1 行")
        );
        assert!(json_format("[1, 2,]", false).is_err());
        assert!(json_format("01", false).is_err());
        assert!(json_format("{\"a\": tru}", false).is_err());
        assert!(json_format("{}\n trailing", false).is_err());
        assert!(json_validate("{\"ok\":true}").unwrap().contains("校验通过"));
        assert!(json_validate("[1,]").is_err());
    }

    #[test]
    fn escapes_and_unescapes_json_strings() {
        let source = "{\"name\":\"Pipit\"}\n第二行\t\\";
        let escaped = json_escape(source).unwrap();
        assert!(escaped.contains("\\\"name\\\""));
        assert_eq!(json_unescape(&escaped).unwrap(), source);
        assert_eq!(json_unescape("\\u4f60\\u597d").unwrap(), "你好");
        assert_eq!(json_unescape("\\uD83D\\uDE00").unwrap(), "😀");
        assert!(json_unescape("\\q").is_err());
        assert!(json_unescape("\\u12").is_err());
    }

    #[test]
    fn computes_unified_git_diff_with_line_numbers_and_deletions_first() {
        let diff = diff_text("alpha\nbeta\ngamma\n", "alpha\nBeta\ngamma\ndelta\n").unwrap();
        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 1);
        assert_eq!(diff.lines[0].text, "--- a/original");
        assert_eq!(diff.lines[1].text, "+++ b/modified");
        assert_eq!(diff.lines[2].tone, DiffTone::Hunk);
        assert_eq!(diff.lines[2].text, "@@ -1,3 +1,4 @@");

        let removed_pos = diff.lines.iter().position(|l| l.text == "-beta").unwrap();
        let added_pos = diff.lines.iter().position(|l| l.text == "+Beta").unwrap();
        assert!(removed_pos < added_pos);
        assert_eq!(diff.lines[removed_pos].old_line, Some(2));
        assert_eq!(diff.lines[removed_pos].new_line, None);
        assert_eq!(diff.lines[removed_pos].marker, "-");
        assert_eq!(diff.lines[removed_pos].content, "beta");
        assert_eq!(diff.lines[added_pos].old_line, None);
        assert_eq!(diff.lines[added_pos].new_line, Some(2));
        assert_eq!(diff.lines[added_pos].marker, "+");
        assert_eq!(diff.lines[added_pos].content, "Beta");
        assert!(
            diff.lines
                .iter()
                .any(|l| l.text == " alpha" && l.old_line == Some(1) && l.new_line == Some(1))
        );
        assert!(
            diff.lines
                .iter()
                .any(|l| l.text == "+delta" && l.new_line == Some(4))
        );
    }

    #[test]
    fn splits_distant_changes_into_separate_u3_hunks() {
        let mut left = (1..=16).map(|n| format!("line-{n}")).collect::<Vec<_>>();
        let mut right = left.clone();
        left[0] = "old-first".to_owned();
        right[0] = "new-first".to_owned();
        left[15] = "old-last".to_owned();
        right[15] = "new-last".to_owned();

        let diff = diff_text(&left.join("\n"), &right.join("\n")).unwrap();
        let hunks = diff
            .lines
            .iter()
            .filter(|line| line.tone == DiffTone::Hunk)
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(hunks, vec!["@@ -1,4 +1,4 @@", "@@ -13,4 +13,4 @@"]);
    }

    #[test]
    fn identical_inputs_report_no_changes() {
        let diff = diff_text("same\nlines\n", "same\nlines\n").unwrap();
        assert_eq!(diff.added, 0);
        assert_eq!(diff.removed, 0);
        assert_eq!(diff.lines.len(), 1);
        assert_eq!(diff.lines[0].tone, DiffTone::Meta);
        assert!(diff.text.is_empty());
    }

    #[test]
    fn rejects_oversized_devtools_inputs() {
        let oversized = "x".repeat(MAX_INPUT_BYTES + 1);
        assert!(json_format(&oversized, false).is_err());
        assert!(diff_text(&oversized, "").is_err());
    }
}
