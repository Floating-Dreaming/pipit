//! Bounded, synchronous macOS HTTP client for the host Capability Broker and
//! the updater.
//!
//! Only called on worker/broker threads — never on the UI thread. URL parsing
//! and redirect/host validation are pure Rust so they are unit-tested on every
//! host; the single transport exchange is a Swift URLSession helper compiled
//! into `libPipitMac.a`.

const MAX_URL_BYTES: usize = 2048;
/// Hard ceiling for followed redirects; callers can request fewer.
const MAX_FOLLOW_REDIRECTS: u32 = 5;
#[cfg(target_os = "macos")]
const MAX_REDIRECT_LOCATION_BYTES: usize = 4096;
#[cfg(target_os = "macos")]
const MIN_TIMEOUT_MS: u32 = 500;
#[cfg(target_os = "macos")]
const MAX_TIMEOUT_MS: u32 = 15_000;

#[cfg(any(target_os = "macos", test))]
const MAX_CONTENT_TYPE_BYTES: usize = 64;

#[cfg(any(target_os = "macos", test))]
fn build_content_type_value(content_type: &str) -> Result<(), String> {
    if content_type.is_empty()
        || content_type.len() > MAX_CONTENT_TYPE_BYTES
        || content_type.chars().any(char::is_control)
    {
        return Err("非法的 Content-Type 请求头".to_owned());
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn validate_method(method: &str) -> Result<String, String> {
    let method = method.trim().to_ascii_uppercase();
    if matches!(method.as_str(), "GET" | "POST" | "PUT" | "DELETE" | "HEAD") {
        Ok(method)
    } else {
        Err(format!("不支持的 HTTP 方法: {method}"))
    }
}

fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Splits an HTTPS URL into `(origin, path_with_query)`. The fragment is
/// dropped because it is never sent on the wire. Only absolute `https://` URLs
/// with a plain host and optional numeric port are accepted.
fn parse_https_url(url: &str) -> Result<(String, String), String> {
    if url.is_empty() || url.len() > MAX_URL_BYTES {
        return Err("HTTP 地址过长或无效".to_owned());
    }
    if url.chars().any(|character| {
        !character.is_ascii()
            || character.is_control()
            || character.is_whitespace()
            || character == '\\'
    }) {
        return Err("HTTP 地址包含非法字符".to_owned());
    }
    let after_scheme = url
        .strip_prefix("https://")
        .ok_or_else(|| "更新地址必须使用 HTTPS".to_owned())?;
    let without_fragment = after_scheme.split('#').next().unwrap_or("");
    let (authority, path) = match without_fragment.find(['/', '?']) {
        Some(index) if without_fragment.as_bytes()[index] == b'?' => (
            &without_fragment[..index],
            format!("/{}", &without_fragment[index..]),
        ),
        Some(index) => (
            &without_fragment[..index],
            without_fragment[index..].to_owned(),
        ),
        None => (without_fragment, "/".to_owned()),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("HTTP 地址格式无效".to_owned());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => {
            if port.is_empty()
                || !port.bytes().all(|byte| byte.is_ascii_digit())
                || port.parse::<u16>().map_or(true, |port| port == 0)
            {
                return Err("HTTP 地址端口无效".to_owned());
            }
            (host, Some(port))
        }
        None => (authority, None),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    {
        return Err("HTTP 地址主机无效".to_owned());
    }
    let origin = match port {
        Some(port) => format!("https://{host}:{port}"),
        None => format!("https://{host}"),
    };
    Ok((origin, path))
}

/// Accepts only HTTPS URLs on `github.com` or a `*.githubusercontent.com`
/// host, the only hosts an update request may touch (GitHub release assets
/// redirect to `objects.githubusercontent.com`).
fn validate_github_https_url(url: &str) -> Result<(), String> {
    let (origin, _path) = parse_https_url(url)?;
    let authority = origin.strip_prefix("https://").unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    let host = host.to_ascii_lowercase();
    if host == "github.com" || host.ends_with(".githubusercontent.com") {
        Ok(())
    } else {
        Err(format!("不允许的更新地址主机：{host}"))
    }
}

/// Resolves a redirect `Location` value against the current URL and validates
/// the result against the GitHub HTTPS allowlist.
fn resolve_redirect_url(base: &str, location: &str) -> Result<String, String> {
    if location.is_empty() || location.len() > MAX_URL_BYTES {
        return Err("重定向地址过长或无效".to_owned());
    }
    if location.chars().any(|character| {
        !character.is_ascii()
            || character.is_control()
            || character.is_whitespace()
            || character == '\\'
    }) {
        return Err("重定向地址包含非法字符".to_owned());
    }
    let (origin, base_path) = parse_https_url(base)?;
    let resolved = if let Some(rest) = location.strip_prefix("https://") {
        format!("https://{rest}")
    } else if let Some(rest) = location.strip_prefix("//") {
        format!("https://{rest}")
    } else if location.contains("://") {
        return Err("重定向地址必须使用 HTTPS".to_owned());
    } else if let Some(rest) = location.strip_prefix('/') {
        format!("{origin}/{rest}")
    } else if let Some(rest) = location.strip_prefix('?') {
        let base_path = base_path.split('?').next().unwrap_or("/");
        format!("{origin}{base_path}?{rest}")
    } else {
        return Err(format!("不支持的重定向地址：{location}"));
    };
    let resolved = resolved.split('#').next().unwrap_or("").to_owned();
    validate_github_https_url(&resolved)?;
    Ok(resolved)
}

#[cfg(target_os = "macos")]
struct ChunkCollector {
    body: Vec<u8>,
    max_bytes: usize,
}

#[cfg(target_os = "macos")]
unsafe extern "C" fn collect_chunk(
    context: *mut core::ffi::c_void,
    data: *const u8,
    len: usize,
) -> bool {
    if context.is_null() {
        return false;
    }
    // SAFETY: `context` points to the `ChunkCollector` local owned by
    // `request_once` on the calling thread; Swift only invokes the sink
    // synchronously before `request_once` returns.
    let collector = unsafe { &mut *(context as *mut ChunkCollector) };
    if len == 0 || data.is_null() {
        return true;
    }
    let remaining = collector.max_bytes.saturating_sub(collector.body.len());
    if remaining == 0 {
        return false;
    }
    let take = len.min(remaining);
    // SAFETY: Swift passes a chunk pointer valid for `len` bytes for the
    // duration of this callback.
    let slice = unsafe { core::slice::from_raw_parts(data, take) };
    collector.body.extend_from_slice(slice);
    collector.body.len() < collector.max_bytes
}

#[cfg(target_os = "macos")]
mod native {
    use std::ffi::{CStr, CString, c_char, c_void};

    use super::{
        ChunkCollector, MAX_REDIRECT_LOCATION_BYTES, build_content_type_value, collect_chunk,
        validate_method,
    };

    type HttpChunkSink = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool;

    unsafe extern "C" {
        fn pipit_http_request_once(
            method: *const c_char,
            url: *const c_char,
            body: *const u8,
            body_len: usize,
            content_type: *const c_char,
            timeout_ms: u32,
            max_bytes: usize,
            out_status: *mut u16,
            out_location: *mut c_char,
            location_capacity: usize,
            sink: Option<HttpChunkSink>,
            sink_context: *mut c_void,
            out_error: *mut c_char,
            error_capacity: usize,
        ) -> bool;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn request_once(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Option<String>, Vec<u8>), String> {
        let method = validate_method(method)?;
        let method = CString::new(method).map_err(|_| "HTTP 方法包含非法字符".to_owned())?;
        let url = CString::new(url).map_err(|_| "HTTP 地址包含非法字符".to_owned())?;
        let content_type = match content_type {
            Some(value) => {
                build_content_type_value(value)?;
                Some(
                    CString::new(value)
                        .map_err(|_| "Content-Type 请求头包含非法字符".to_owned())?,
                )
            }
            None => None,
        };
        let timeout_ms = timeout_ms.clamp(super::MIN_TIMEOUT_MS, super::MAX_TIMEOUT_MS);
        let mut collector = ChunkCollector {
            body: Vec::new(),
            max_bytes,
        };
        let mut status: u16 = 0;
        let mut location = [0 as c_char; MAX_REDIRECT_LOCATION_BYTES];
        let mut error = [0 as c_char; 512];
        let body_ptr = if body.is_empty() {
            std::ptr::null()
        } else {
            body.as_ptr()
        };
        let content_type_ptr = content_type
            .as_ref()
            .map_or(std::ptr::null(), |value| value.as_ptr());
        // SAFETY: all pointers are valid for the duration of the call; `sink`
        // only writes into the stack-owned `collector`; Swift does not retain
        // the context pointer after the call returns.
        // SAFETY: `method`/`url`/`content_type` are NUL-terminated CStrings that
        // outlive the call; `body` stays alive while Swift copies it; output
        // buffers are stack-owned and sized as declared.
        let ok = unsafe {
            pipit_http_request_once(
                method.as_ptr(),
                url.as_ptr(),
                body_ptr,
                body.len(),
                content_type_ptr,
                timeout_ms,
                max_bytes,
                &mut status,
                location.as_mut_ptr(),
                location.len(),
                Some(collect_chunk),
                (&mut collector as *mut ChunkCollector).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if !ok {
            // SAFETY: Swift always NUL-terminates the fixed error buffer.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            return Err(if message.is_empty() {
                "HTTP 请求失败".to_owned()
            } else {
                message
            });
        }
        // SAFETY: Swift always NUL-terminates the fixed location buffer.
        let location = unsafe { CStr::from_ptr(location.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let location = if location.is_empty() {
            None
        } else {
            Some(location)
        };
        Ok((status, location, collector.body))
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn request_once(
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Option<String>, Vec<u8>), String> {
        Err("当前平台尚未实现原生 HTTP 请求".to_owned())
    }
}

pub fn send_http_request(
    method: &str,
    url: &str,
    body: &[u8],
    content_type: Option<&str>,
    timeout_ms: u32,
    max_bytes: usize,
) -> Result<(u16, Vec<u8>), String> {
    native::request_once(method, url, body, content_type, timeout_ms, max_bytes)
        .map(|(status, _location, body)| (status, body))
}

/// Performs a GET request and follows up to `max_redirects` redirects (hard
/// capped at 5). Every URL touched — the initial one and each resolved
/// `Location` — must be HTTPS on `github.com` or `*.githubusercontent.com`.
pub fn send_http_get_follow_redirects(
    url: &str,
    timeout_ms: u32,
    max_bytes: usize,
    max_redirects: u32,
) -> Result<(u16, Vec<u8>), String> {
    validate_github_https_url(url)?;
    let max_redirects = max_redirects.min(MAX_FOLLOW_REDIRECTS);
    let mut current = url.split('#').next().unwrap_or("").to_owned();
    let mut followed = 0u32;
    loop {
        let (status, location, body) =
            native::request_once("GET", &current, &[], None, timeout_ms, max_bytes)?;
        if !is_redirect_status(status) {
            return Ok((status, body));
        }
        if followed >= max_redirects {
            return Err("HTTP 重定向次数过多".to_owned());
        }
        let location = location.ok_or_else(|| "HTTP 重定向缺少 Location 响应头".to_owned())?;
        current = resolve_redirect_url(&current, &location)?;
        followed += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_content_type_value, is_redirect_status, parse_https_url, resolve_redirect_url,
        validate_github_https_url, validate_method,
    };

    #[test]
    fn github_update_urls_are_strictly_validated() {
        for accepted in [
            "https://github.com/Floating-Dreaming/pipit/releases.atom",
            "https://github.com/Floating-Dreaming/pipit/releases/latest/download/update-manifest.txt",
            "https://github.com:443/Floating-Dreaming/pipit/releases/download/v0.1.0/a.zip",
            "https://objects.githubusercontent.com/file",
        ] {
            assert!(
                validate_github_https_url(accepted).is_ok(),
                "{accepted} must be accepted"
            );
        }
        for rejected in [
            "http://github.com/Floating-Dreaming/pipit/releases.atom",
            "https://api.github.com/repos/Floating-Dreaming/pipit/releases/latest",
            "https://evil.example.com/github.com",
            "https://github.com.evil.example/a",
            "https://user@github.com/a",
            "https://github.com:0/a",
            "https://github.com/a b",
            "https://github.com/\\evil",
            "",
        ] {
            assert!(
                validate_github_https_url(rejected).is_err(),
                "{rejected} must be rejected"
            );
        }
    }

    #[test]
    fn redirects_are_resolved_and_kept_on_github_hosts() {
        let base = "https://github.com/Floating-Dreaming/pipit/releases/latest";
        assert_eq!(
            resolve_redirect_url(base, "/Floating-Dreaming/pipit/releases/tag/v0.13.2").unwrap(),
            "https://github.com/Floating-Dreaming/pipit/releases/tag/v0.13.2"
        );
        assert_eq!(
            resolve_redirect_url(base, "https://objects.githubusercontent.com/file").unwrap(),
            "https://objects.githubusercontent.com/file"
        );
        for rejected in [
            "https://evil.example.com/a",
            "http://github.com/a",
            "//evil.example.com/a",
            "file:///etc/passwd",
            "",
            "/has space",
        ] {
            assert!(
                resolve_redirect_url(base, rejected).is_err(),
                "{rejected:?} must be rejected"
            );
        }
    }

    #[test]
    fn helpers_match_platform_contract() {
        assert!(is_redirect_status(301));
        assert!(is_redirect_status(308));
        assert!(!is_redirect_status(200));
        assert_eq!(
            parse_https_url("https://github.com/a?x=1#frag").unwrap(),
            ("https://github.com".to_owned(), "/a?x=1".to_owned())
        );
        assert_eq!(validate_method(" get ").unwrap(), "GET");
        assert!(validate_method("PATCH").is_err());
        assert!(validate_method("CONNECT").is_err());
        assert!(build_content_type_value("application/json").is_ok());
        assert!(build_content_type_value("").is_err());
        assert!(build_content_type_value("text/plain\r\nX: y").is_err());
    }
}
