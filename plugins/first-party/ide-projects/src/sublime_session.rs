//! Bounded byte scanning for Sublime Text's private session file.
//!
//! Only the two exact arrays needed for recent projects are extracted from
//! the fixed head/tail windows. The rest of the session (including unsaved
//! buffers and search history) is never deserialized, logged, or passed to
//! any diagnostics.

pub(crate) const SUBLIME_MAX_ENTRIES: usize = 500;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ParsedArray {
    Values(Vec<String>),
    MissingKey,
    Unsupported,
    Truncated,
    Corrupt,
}

#[derive(Debug, PartialEq, Eq)]
enum ScanError {
    Unsupported,
    Truncated,
}

pub(crate) fn extract_folder_history(head: &[u8]) -> ParsedArray {
    let start = match find_root_object(head) {
        Ok(Some(index)) => index,
        Ok(None) => return ParsedArray::Unsupported,
        Err(ScanError::Truncated) => return ParsedArray::Truncated,
        Err(ScanError::Unsupported) => return ParsedArray::Unsupported,
    };
    match find_object_array(head, start, b"folder_history") {
        Ok(Some(slice)) => parse_string_array(slice),
        Ok(None) => ParsedArray::MissingKey,
        Err(ScanError::Truncated) => ParsedArray::Truncated,
        Err(ScanError::Unsupported) => ParsedArray::Unsupported,
    }
}

pub(crate) fn extract_recent_workspaces(tail: &[u8]) -> ParsedArray {
    let workspaces_object = match find_tail_top_level_object(tail, b"workspaces") {
        Ok(Some(index)) => index,
        Ok(None) => return ParsedArray::MissingKey,
        Err(ScanError::Truncated) => return ParsedArray::Truncated,
        Err(ScanError::Unsupported) => return ParsedArray::Unsupported,
    };
    match find_object_array(tail, workspaces_object, b"recent_workspaces") {
        Ok(Some(slice)) => parse_string_array(slice),
        Ok(None) => ParsedArray::MissingKey,
        Err(ScanError::Truncated) => ParsedArray::Truncated,
        Err(ScanError::Unsupported) => ParsedArray::Unsupported,
    }
}

fn parse_string_array(slice: &[u8]) -> ParsedArray {
    let mut values = match serde_json::from_slice::<Vec<String>>(slice) {
        Ok(values) => values,
        Err(_) => return ParsedArray::Corrupt,
    };
    values.truncate(SUBLIME_MAX_ENTRIES);
    ParsedArray::Values(values)
}

fn find_root_object(bytes: &[u8]) -> Result<Option<usize>, ScanError> {
    let mut index = 0usize;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        index = 3;
    }
    index = skip_ws(bytes, index);
    if index >= bytes.len() {
        return Err(ScanError::Truncated);
    }
    if bytes[index] != b'{' {
        return Ok(None);
    }
    Ok(Some(index))
}

fn find_object_array<'a>(
    bytes: &'a [u8],
    object_start: usize,
    key: &[u8],
) -> Result<Option<&'a [u8]>, ScanError> {
    if bytes.get(object_start) != Some(&b'{') {
        return Ok(None);
    }
    let mut index = skip_ws(bytes, object_start + 1);
    if index >= bytes.len() {
        return Err(ScanError::Truncated);
    }
    if bytes[index] == b'}' {
        return Ok(None);
    }
    loop {
        if bytes.get(index) != Some(&b'"') {
            return Err(ScanError::Unsupported);
        }
        let key_start = index;
        let key_end = skip_string(bytes, key_start)?;
        let raw_key = &bytes[key_start + 1..key_end - 1];
        index = skip_ws(bytes, key_end);
        if bytes.get(index) != Some(&b':') {
            return Err(ScanError::Unsupported);
        }
        index = skip_ws(bytes, index + 1);
        if index >= bytes.len() {
            return Err(ScanError::Truncated);
        }
        if raw_key == key {
            if bytes[index] != b'[' {
                return Ok(None);
            }
            let end = skip_balanced(bytes, index)?;
            return Ok(Some(&bytes[index..end]));
        }
        index = skip_json_value(bytes, index)?;
        index = skip_ws(bytes, index);
        if index >= bytes.len() {
            return Err(ScanError::Truncated);
        }
        match bytes[index] {
            b',' => {
                index = skip_ws(bytes, index + 1);
                if index >= bytes.len() {
                    return Err(ScanError::Truncated);
                }
            }
            b'}' => return Ok(None),
            _ => return Err(ScanError::Unsupported),
        }
    }
}

/// Finds a top-level key's object value in a tail window by scanning from the
/// end of the complete JSON document. This keeps the scan synchronized even
/// when the tail starts in the middle of an earlier string or object.
fn find_tail_top_level_object(bytes: &[u8], key: &[u8]) -> Result<Option<usize>, ScanError> {
    let mut end = bytes.len();
    while end > 0 && is_ws(bytes[end - 1]) {
        end -= 1;
    }
    if end == 0 || bytes[end - 1] != b'}' {
        return Err(ScanError::Truncated);
    }
    let mut depth = 0usize;
    let mut pos = end;
    while pos > 0 {
        let index = pos - 1;
        let byte = bytes[index];
        match byte {
            b'"' => {
                let Some(opening) = find_opening_quote(bytes, index) else {
                    // The tail window starts inside a string; any target key
                    // must have been to its right, so it is not in this window.
                    return Ok(None);
                };
                if depth == 1 {
                    let content = &bytes[opening + 1..index];
                    let mut after = skip_ws(bytes, index + 1);
                    if bytes.get(after) == Some(&b':') {
                        after = skip_ws(bytes, after + 1);
                        if content == key {
                            if bytes.get(after) != Some(&b'{') {
                                return Err(ScanError::Unsupported);
                            }
                            return Ok(Some(after));
                        }
                    }
                }
                pos = opening;
            }
            b'}' | b']' => {
                depth += 1;
                pos = index;
            }
            b'{' | b'[' => {
                if depth == 0 {
                    return Err(ScanError::Unsupported);
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(None);
                }
                pos = index;
            }
            _ => {
                pos = index;
            }
        }
    }
    Ok(None)
}

fn find_opening_quote(bytes: &[u8], closing: usize) -> Option<usize> {
    let mut index = closing;
    while index > 0 {
        index -= 1;
        if bytes[index] == b'"' {
            let mut backslashes = 0usize;
            let mut probe = index;
            while probe > 0 && bytes[probe - 1] == b'\\' {
                backslashes += 1;
                probe -= 1;
            }
            if backslashes.is_multiple_of(2) {
                return Some(index);
            }
        }
    }
    None
}

fn skip_json_value(bytes: &[u8], start: usize) -> Result<usize, ScanError> {
    let index = skip_ws(bytes, start);
    let Some(byte) = bytes.get(index).copied() else {
        return Err(ScanError::Truncated);
    };
    match byte {
        b'"' => skip_string(bytes, index),
        b'{' | b'[' => skip_balanced(bytes, index),
        _ => {
            let mut cursor = index;
            while cursor < bytes.len() {
                let current = bytes[cursor];
                if is_ws(current) || matches!(current, b',' | b'}' | b']') {
                    break;
                }
                cursor += 1;
            }
            if cursor == index {
                Err(ScanError::Unsupported)
            } else if cursor >= bytes.len() {
                Err(ScanError::Truncated)
            } else {
                Ok(cursor)
            }
        }
    }
}

fn skip_string(bytes: &[u8], open: usize) -> Result<usize, ScanError> {
    if bytes.get(open) != Some(&b'"') {
        return Err(ScanError::Unsupported);
    }
    let mut index = open + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => {
                index += 2;
                if index > bytes.len() {
                    return Err(ScanError::Truncated);
                }
            }
            b'"' => return Ok(index + 1),
            _ => index += 1,
        }
    }
    Err(ScanError::Truncated)
}

fn skip_balanced(bytes: &[u8], start: usize) -> Result<usize, ScanError> {
    match bytes.get(start) {
        Some(b'{') | Some(b'[') => {}
        _ => return Err(ScanError::Unsupported),
    }
    let mut depth = 0usize;
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index = skip_string(bytes, index)?;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                if depth == 0 {
                    return Err(ScanError::Unsupported);
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    Err(ScanError::Truncated)
}

fn skip_ws(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && is_ws(bytes[index]) {
        index += 1;
    }
    index
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(outcome: ParsedArray) -> Vec<String> {
        match outcome {
            ParsedArray::Values(values) => values,
            other => panic!("expected values, got {other:?}"),
        }
    }

    #[test]
    fn extracts_array_from_head_and_tail_and_ignores_other_fields() {
        let head = br#"{"folder_history":["C:/one","C:/two"],"windows":[{"buffer":"secret"}]}"#;
        assert_eq!(
            values(extract_folder_history(head)),
            vec!["C:/one".to_owned(), "C:/two".to_owned()]
        );

        let tail = br#""buffers":[{"text":"secret"}],"workspaces":{"recent_workspaces":["C:/a.sublime-project","C:/b.sublime-workspace"],"other":true}}"#;
        assert_eq!(
            values(extract_recent_workspaces(tail)),
            vec![
                "C:/a.sublime-project".to_owned(),
                "C:/b.sublime-workspace".to_owned()
            ]
        );
    }

    #[test]
    fn tail_scan_ignores_fake_keys_inside_nested_strings_and_objects() {
        let tail = br#""windows":[{"content":"\"workspaces\":{\"recent_workspaces\":[\"C:/fake\"]}","other":{"workspaces":{"recent_workspaces":["C:/nested"]}}}],"workspaces":{"recent_workspaces":["C:/real"]}}"#;
        assert_eq!(
            values(extract_recent_workspaces(tail)),
            vec!["C:/real".to_owned()]
        );

        let cut_tail =
            br#"g text that was cut"],"workspaces":{"recent_workspaces":["C:/after-cut"]}}"#;
        assert_eq!(
            values(extract_recent_workspaces(cut_tail)),
            vec!["C:/after-cut".to_owned()]
        );
    }

    #[test]
    fn reports_missing_keys_bad_json_invalid_utf8_and_truncation() {
        assert_eq!(
            extract_folder_history(br#"{"other":[]}"#),
            ParsedArray::MissingKey
        );
        assert_eq!(
            extract_folder_history(br#"{"folder_history":["C:/a""#),
            ParsedArray::Truncated
        );
        assert_eq!(
            extract_folder_history(br#"{"folder_history":["C:/a",]}""#),
            ParsedArray::Corrupt
        );
        assert_eq!(
            extract_folder_history(b"{\"folder_history\":[\"C:/\xff\"]}"),
            ParsedArray::Corrupt
        );
        assert_eq!(
            extract_folder_history(br#"{"folder_history":["C:/\q"]}"#),
            ParsedArray::Corrupt
        );
        assert_eq!(
            extract_folder_history(b"not json"),
            ParsedArray::Unsupported
        );

        assert_eq!(
            extract_recent_workspaces(br#"{"windows":[]}"#),
            ParsedArray::MissingKey
        );
        assert_eq!(
            extract_recent_workspaces(br#"{"workspaces":{"recent_workspaces":["C:/a""#),
            ParsedArray::Truncated
        );
        assert_eq!(
            extract_recent_workspaces(br#"{"workspaces":{"recent_workspaces":["bad\q"]}}"#),
            ParsedArray::Corrupt
        );
        assert_eq!(
            extract_recent_workspaces(br#"{"workspaces":{"other":1}}"#),
            ParsedArray::MissingKey
        );
    }

    #[test]
    fn truncates_lists_at_five_hundred_entries() {
        let entries = (0..=SUBLIME_MAX_ENTRIES)
            .map(|index| format!("\"C:/P{index:03}\""))
            .collect::<Vec<_>>()
            .join(",");
        let session = format!(r#"{{"folder_history":[{entries}]}}"#);
        let parsed = values(extract_folder_history(session.as_bytes()));
        assert_eq!(parsed.len(), SUBLIME_MAX_ENTRIES);
        assert_eq!(parsed[0], "C:/P000");
        assert_eq!(parsed[499], "C:/P499");
    }

    #[test]
    fn escapes_inside_strings_do_not_desynchronize_scanning() {
        let head = br#"{"note":"a } ] \" { [ \\","folder_history":["C:/a\"b"]}"#;
        assert_eq!(
            values(extract_folder_history(head)),
            vec!["C:/a\"b".to_owned()]
        );
    }
}
