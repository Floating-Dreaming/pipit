//! Shared path normalization, validation, and project naming helpers.

pub(super) const MAX_PATH_BYTES: usize = 1024;

pub(crate) fn file_uri_to_path(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.len() < 7 || !uri.as_bytes()[..7].eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let raw = uri[7..].split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(raw)?;
    let decoded = if let Some((host, rest)) = decoded.split_once('/')
        && host.eq_ignore_ascii_case("localhost")
    {
        format!("/{rest}")
    } else {
        decoded
    };
    if let Some(local) = decoded.strip_prefix('/') {
        if is_windows_drive_path(local.as_bytes()) {
            return Some(normalize_windows_path(local));
        }
        if decoded.starts_with("//") {
            return Some(normalize_windows_path(&decoded));
        }
        (!decoded.is_empty()).then(|| normalize_posix_path(&decoded))
    } else if !decoded.is_empty() {
        Some(normalize_windows_path(&format!("//{decoded}")))
    } else {
        None
    }
}

pub(super) fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_value(high)? << 4) | hex_value(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

pub(super) fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(super) fn normalize_windows_path(path: &str) -> String {
    let mut normalized = path.trim().replace('/', "\\");
    while normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    normalized
}

pub(super) fn normalize_posix_path(path: &str) -> String {
    let mut normalized = String::with_capacity(path.len());
    let mut previous_slash = false;
    for character in path.trim().chars() {
        if character == '/' {
            if !previous_slash {
                normalized.push('/');
            }
            previous_slash = true;
        } else {
            normalized.push(character);
            previous_slash = false;
        }
    }
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    normalized
}

pub(super) fn normalize_path(path: &str) -> String {
    if looks_like_windows_path(path) {
        normalize_windows_path(path)
    } else {
        normalize_posix_path(path)
    }
}

pub(crate) fn looks_like_windows_path(path: &str) -> bool {
    is_windows_drive_path(path.as_bytes())
        || path.starts_with("\\\\")
        || path.starts_with("//")
        || (!path.starts_with('/') && path.contains('\\'))
}

pub(super) fn is_windows_drive_path(bytes: &[u8]) -> bool {
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

pub(crate) fn join_home_path(home: &str, rest: &str) -> Option<String> {
    let home = home.trim_end_matches(['/', '\\']);
    let rest = rest.trim_start_matches(['/', '\\']);
    if home.is_empty() || rest.is_empty() {
        return None;
    }
    let separator = if looks_like_windows_path(home) {
        '\\'
    } else {
        '/'
    };
    Some(normalize_path(&format!("{home}{separator}{rest}")))
}

pub(crate) fn local_home_dir() -> Option<String> {
    let variables: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };
    variables.iter().find_map(|name| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
}

pub(crate) fn validate_project_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.chars().any(char::is_control) {
        return None;
    }
    let normalized = normalize_path(path);
    let bytes = normalized.as_bytes();
    let drive_path =
        bytes.len() >= 4 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let unc_path = normalized.starts_with("\\\\")
        && normalized[2..]
            .split('\\')
            .filter(|part| !part.is_empty())
            .count()
            >= 2;
    let posix_path = normalized.starts_with('/') && normalized.len() > 1;
    (drive_path || unc_path || posix_path).then_some(normalized)
}

/// Strict local-only project path validation used for every discovered
/// candidate before metadata materialization. Rejects UNC, WSL, verbatim,
/// URI, relative, `..`, control, replacement-character and overlong paths.
pub(crate) fn validate_local_project_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.contains('\u{FFFD}')
        || path.contains("://")
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return None;
    }
    let normalized = normalize_path(path);
    if normalized.starts_with("\\\\") || normalized.starts_with("//") {
        return None;
    }
    let bytes = normalized.as_bytes();
    let drive_path =
        bytes.len() >= 4 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let posix_path = normalized.starts_with('/') && normalized.len() > 1;
    (drive_path || posix_path).then_some(normalized)
}

pub(crate) fn normalize_sublime_session_path(raw: &str, windows_style: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) || trimmed.contains('\u{FFFD}') {
        return None;
    }
    let candidate = if windows_style {
        if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
            return None;
        }
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b'/'
        {
            let drive = bytes[1] as char;
            format!("{drive}:\\{}", &trimmed[3..])
        } else if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\')
        {
            trimmed.to_owned()
        } else {
            return None;
        }
    } else {
        if !trimmed.starts_with('/') || trimmed.starts_with("//") {
            return None;
        }
        trimmed.to_owned()
    };
    validate_local_project_path(&candidate)
}

pub(crate) fn project_name(path: &str) -> Option<String> {
    let leaf = path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())?
        .trim();
    if leaf.is_empty() {
        return None;
    }
    let lower = leaf.to_ascii_lowercase();
    let name = if lower.ends_with(".code-workspace") {
        &leaf[..leaf.len() - ".code-workspace".len()]
    } else if lower.ends_with(".sublime-project") {
        &leaf[..leaf.len() - ".sublime-project".len()]
    } else {
        leaf
    };
    (!name.is_empty()).then(|| name.to_owned())
}

pub(super) fn project_identity_path(path: &str) -> String {
    let normalized = normalize_path(path);
    if looks_like_windows_path(&normalized) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}
