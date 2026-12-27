//! Bounded, synchronous WinHTTP client for the host Capability Broker and the
//! updater.
//!
//! Only called on worker/broker threads — never on the UI thread.

#[cfg(any(windows, test))]
const MAX_CONTENT_TYPE_BYTES: usize = 64;

#[cfg(any(windows, test))]
const MAX_URL_BYTES: usize = 2048;

#[cfg(any(windows, test))]
const MAX_REDIRECT_LOCATION_BYTES: usize = 4096;

/// Hard ceiling for followed redirects; callers can request fewer.
#[cfg(any(windows, test))]
const MAX_FOLLOW_REDIRECTS: u32 = 5;

/// Builds the extra `Content-Type` request header as NUL-free UTF-16. Rejects
/// empty, overlong, or control-character values so a header value can never
/// inject additional headers or request lines.
#[cfg(any(windows, test))]
fn build_content_type_header(content_type: &str) -> Result<Vec<u16>, String> {
    if content_type.is_empty()
        || content_type.len() > MAX_CONTENT_TYPE_BYTES
        || content_type.chars().any(char::is_control)
    {
        return Err("非法的 Content-Type 请求头".to_owned());
    }
    Ok(format!("Content-Type: {content_type}\r\n")
        .encode_utf16()
        .collect())
}

#[cfg(any(windows, test))]
fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Splits an HTTPS URL into `(origin, path_with_query)`. The fragment is
/// dropped because it is never sent on the wire. Only absolute `https://`
/// URLs with a plain host and optional numeric port are accepted.
#[cfg(any(windows, test))]
fn parse_https_url(url: &str) -> Result<(String, String), String> {
    if url.is_empty() || url.len() > MAX_URL_BYTES {
        return Err("HTTP 地址长度无效".to_owned());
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
        return Err("HTTP 地址主机无效".to_owned());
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
/// host, the only hosts an update download may touch (GitHub release assets
/// redirect to `objects.githubusercontent.com`).
#[cfg(any(windows, test))]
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
#[cfg(any(windows, test))]
fn resolve_redirect_url(base: &str, location: &str) -> Result<String, String> {
    if location.is_empty() || location.len() > MAX_URL_BYTES {
        return Err("重定向地址长度无效".to_owned());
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

#[cfg(windows)]
mod platform {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
        WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts,
    };

    use super::{
        MAX_FOLLOW_REDIRECTS, MAX_REDIRECT_LOCATION_BYTES, build_content_type_header,
        is_redirect_status, resolve_redirect_url, validate_github_https_url,
    };

    const INTERNET_SCHEME_HTTPS: i32 = 2;

    struct HInternet(*mut core::ffi::c_void);

    impl Drop for HInternet {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Handle was returned by a WinHTTP open/connect/request call and has not been closed.
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Reads the `Location` response header as UTF-8, bounded to
    /// `MAX_REDIRECT_LOCATION_BYTES`. Returns `None` when the header is absent.
    fn query_location_header(request: *mut core::ffi::c_void) -> Result<Option<String>, String> {
        if request.is_null() {
            return Ok(None);
        }
        let mut buffer = vec![0u16; MAX_REDIRECT_LOCATION_BYTES / 2];
        let mut length = (buffer.len() * 2) as u32;
        // SAFETY: `request` is a valid request handle after a received
        // response; the header name is null for standard WinHTTP queries and
        // `buffer` holds `length` writable bytes.
        let ok = unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_LOCATION,
                null(),
                buffer.as_mut_ptr().cast::<core::ffi::c_void>(),
                &mut length,
                null_mut(),
            )
        };
        if ok == 0 {
            // SAFETY: GetLastError reads the calling thread's last-error code.
            let error = unsafe { GetLastError() };
            if error == ERROR_INSUFFICIENT_BUFFER {
                return Err("HTTP 重定向地址过长".to_owned());
            }
            return Ok(None);
        }
        let end = buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(buffer.len());
        let value = String::from_utf16_lossy(&buffer[..end]);
        let value = value.trim().to_owned();
        if value.is_empty() {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }

    /// Performs a single bounded HTTP exchange without following redirects.
    /// When `capture_redirect` is set, redirect responses skip the body and
    /// return the raw `Location` header instead.
    #[allow(clippy::too_many_arguments)]
    fn request_once(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
        capture_redirect: bool,
    ) -> Result<(u16, Option<String>, Vec<u8>), String> {
        let method_upper = method.trim().to_ascii_uppercase();
        if !matches!(
            method_upper.as_str(),
            "GET" | "POST" | "PUT" | "DELETE" | "HEAD"
        ) {
            return Err(format!("不支持的 HTTP 方法: {method}"));
        }
        let content_type_header = match content_type {
            Some(value) => Some(build_content_type_header(value)?),
            None => None,
        };

        let wide_url = wide_null(url);
        let mut host_buf = vec![0u16; 256];
        let mut path_buf = vec![0u16; 2048];
        let mut extra_buf = vec![0u16; 2048];
        let mut components = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: host_buf.as_mut_ptr(),
            dwHostNameLength: host_buf.len() as u32,
            lpszUrlPath: path_buf.as_mut_ptr(),
            dwUrlPathLength: path_buf.len() as u32,
            lpszExtraInfo: extra_buf.as_mut_ptr(),
            dwExtraInfoLength: extra_buf.len() as u32,
            ..Default::default()
        };
        // SAFETY: `wide_url` is NUL-terminated UTF-16 and output buffers match their lengths.
        let cracked = unsafe { WinHttpCrackUrl(wide_url.as_ptr(), 0, 0, &mut components) };
        if cracked == 0 {
            return Err("无法解析目标 URL".to_owned());
        }
        let host = String::from_utf16_lossy(&host_buf[..components.dwHostNameLength as usize]);
        let mut full_path =
            String::from_utf16_lossy(&path_buf[..components.dwUrlPathLength as usize]);
        if components.dwExtraInfoLength > 0 {
            full_path.push_str(&String::from_utf16_lossy(
                &extra_buf[..components.dwExtraInfoLength as usize],
            ));
        }
        if full_path.is_empty() {
            full_path.push('/');
        }
        let port = components.nPort;
        let secure = components.nScheme == INTERNET_SCHEME_HTTPS;

        let agent = wide_null("Pipit/0.1");
        // SAFETY: `agent` is NUL-terminated UTF-16.
        let session = HInternet(unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            )
        });
        if session.0.is_null() {
            return Err("无法初始化 WinHTTP 会话".to_owned());
        }
        let t = timeout_ms.clamp(500, 15_000) as i32;
        // SAFETY: `session.0` is a valid WinHTTP session handle.
        unsafe {
            let _ = WinHttpSetTimeouts(session.0, t, t, t, t);
        }

        let wide_host = wide_null(&host);
        // SAFETY: `session.0` and `wide_host` are valid.
        let connect = HInternet(unsafe { WinHttpConnect(session.0, wide_host.as_ptr(), port, 0) });
        if connect.0.is_null() {
            return Err(format!("无法连接到主机 {host}"));
        }

        let wide_method = wide_null(&method_upper);
        let wide_path = wide_null(&full_path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        // SAFETY: Handles and NUL-terminated strings are valid.
        let request = HInternet(unsafe {
            WinHttpOpenRequest(
                connect.0,
                wide_method.as_ptr(),
                wide_path.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        });
        if request.0.is_null() {
            return Err("无法创建 HTTP 请求".to_owned());
        }

        // Never follow redirects in WinHTTP itself: a redirected POST could
        // replay the body or signed form data to a host outside the plugin's
        // network allowlist. Redirects are resolved explicitly by callers.
        let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        // SAFETY: `request.0` is valid and `redirect_policy` is a 4-byte u32 option buffer.
        let redirect_disabled = unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&redirect_policy as *const u32).cast::<core::ffi::c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if redirect_disabled == 0 {
            return Err("无法禁用 HTTP 重定向".to_owned());
        }

        let body_ptr = if body.is_empty() {
            null()
        } else {
            body.as_ptr().cast::<core::ffi::c_void>()
        };
        let body_len = body.len() as u32;
        let (headers_ptr, headers_len) = match &content_type_header {
            Some(header) => (header.as_ptr(), header.len() as u32),
            None => (null(), 0),
        };
        // SAFETY: `request.0` is valid; `headers_ptr` points to `headers_len`
        // UTF-16 units when non-null; `body_ptr` points to `body_len` bytes when non-null.
        let sent = unsafe {
            WinHttpSendRequest(
                request.0,
                headers_ptr,
                headers_len,
                body_ptr,
                body_len,
                body_len,
                0,
            )
        };
        if sent == 0 {
            return Err("发送 HTTP 请求失败".to_owned());
        }
        // SAFETY: `request.0` is valid after WinHttpSendRequest succeeded.
        let received = unsafe { WinHttpReceiveResponse(request.0, null_mut()) };
        if received == 0 {
            return Err("接收 HTTP 响应超时或失败".to_owned());
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        // SAFETY: `status_code` matches `status_len` for WINHTTP_QUERY_FLAG_NUMBER.
        unsafe {
            let _ = WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32).cast::<core::ffi::c_void>(),
                &mut status_len,
                null_mut(),
            );
        }
        let status = status_code as u16;

        if capture_redirect && is_redirect_status(status) {
            let location = query_location_header(request.0)?;
            return Ok((status, location, Vec::new()));
        }

        let mut response = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let remaining = max_bytes.saturating_sub(response.len());
            if remaining == 0 {
                break;
            }
            let to_read = remaining.min(chunk.len()) as u32;
            let mut bytes_read: u32 = 0;
            // SAFETY: `chunk` has at least `to_read` writable bytes.
            let ok = unsafe {
                WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr().cast::<core::ffi::c_void>(),
                    to_read,
                    &mut bytes_read,
                )
            };
            if ok == 0 || bytes_read == 0 {
                break;
            }
            response.extend_from_slice(&chunk[..bytes_read as usize]);
        }

        Ok((status, None, response))
    }

    pub fn send_http_request(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        request_once(
            method,
            url,
            body,
            content_type,
            timeout_ms,
            max_bytes,
            false,
        )
        .map(|(status, _location, body)| (status, body))
    }

    /// Performs a GET request and follows up to `max_redirects` redirects
    /// (hard-capped at 5). Every URL touched — the initial one and each
    /// resolved `Location` — must be HTTPS on `github.com` or
    /// `*.githubusercontent.com`; WinHTTP itself never follows a redirect.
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
                request_once("GET", &current, &[], None, timeout_ms, max_bytes, true)?;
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
}

#[cfg(not(windows))]
mod platform {
    pub fn send_http_request(
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("当前平台暂未实现原生 HTTP 传输".to_owned())
    }

    pub fn send_http_get_follow_redirects(
        _url: &str,
        _timeout_ms: u32,
        _max_bytes: usize,
        _max_redirects: u32,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("当前平台暂未实现原生 HTTP 传输".to_owned())
    }
}

pub use platform::{send_http_get_follow_redirects, send_http_request};

#[cfg(test)]
mod tests {
    use super::{
        build_content_type_header, is_redirect_status, parse_https_url, resolve_redirect_url,
        validate_github_https_url,
    };

    #[test]
    fn content_type_header_is_formatted_and_rejects_unsafe_values() {
        let header = build_content_type_header("application/x-www-form-urlencoded").unwrap();
        assert_eq!(
            String::from_utf16(&header).unwrap(),
            "Content-Type: application/x-www-form-urlencoded\r\n"
        );
        let header = build_content_type_header("application/json").unwrap();
        assert_eq!(
            String::from_utf16(&header).unwrap(),
            "Content-Type: application/json\r\n"
        );

        for rejected in [
            String::new(),
            "a".repeat(65),
            "application/json\r\nX-Injected: 1".into(),
            "application/json\r\n".into(),
            "application/json\n".into(),
            "application/json\r".into(),
            "application/json\0".into(),
            "application/json\t".into(),
        ] {
            assert!(
                build_content_type_header(&rejected).is_err(),
                "{rejected:?} must be rejected"
            );
        }
    }

    #[test]
    fn redirect_statuses_are_recognized() {
        for status in [301, 302, 303, 307, 308] {
            assert!(is_redirect_status(status), "{status} is a redirect");
        }
        for status in [200, 204, 300, 304, 400, 404, 500] {
            assert!(!is_redirect_status(status), "{status} is not a redirect");
        }
    }

    #[test]
    fn only_github_https_hosts_are_allowed() {
        for allowed in [
            "https://github.com/Floating-Dreaming/pipit/releases/latest/download/update-manifest.txt",
            "https://objects.githubusercontent.com/github-production-release-asset/123",
            "https://release-assets.githubusercontent.com/some/path",
            "https://github.com:443/path",
            "https://GITHUB.COM/path",
        ] {
            assert!(
                validate_github_https_url(allowed).is_ok(),
                "{allowed} should be allowed"
            );
        }

        for rejected in [
            "",
            "http://github.com/file",
            "http://objects.githubusercontent.com/file",
            "https://evil.com/file",
            "https://evilgithub.com/file",
            "https://github.com.evil.com/file",
            "https://githubusercontent.com/file",
            "https://github.com./file",
            "https://user@github.com/file",
            "https://github.com:0/file",
            "https://github.com:abc/file",
            "https://github.com/file with space",
            "https://github.com/\u{4e2d}\u{6587}",
            "https://git-hub.com/file",
            "ftp://github.com/file",
            "https://github.com:443:443/file",
        ] {
            assert!(
                validate_github_https_url(rejected).is_err(),
                "{rejected:?} should be rejected"
            );
        }
    }

    #[test]
    fn relative_redirect_locations_resolve_against_the_current_url() {
        let base = "https://github.com/Floating-Dreaming/pipit/releases/download/v0.11.0/pipit.exe";

        assert_eq!(
            resolve_redirect_url(
                base,
                "https://objects.githubusercontent.com/github-production-release-asset/1?x=1"
            )
            .unwrap(),
            "https://objects.githubusercontent.com/github-production-release-asset/1?x=1"
        );
        assert_eq!(
            resolve_redirect_url(base, "//objects.githubusercontent.com/a/b").unwrap(),
            "https://objects.githubusercontent.com/a/b"
        );
        assert_eq!(
            resolve_redirect_url(base, "/Floating-Dreaming/pipit/releases/download/x").unwrap(),
            "https://github.com/Floating-Dreaming/pipit/releases/download/x"
        );
        assert_eq!(
            resolve_redirect_url(base, "?token=abc").unwrap(),
            "https://github.com/Floating-Dreaming/pipit/releases/download/v0.11.0/pipit.exe?token=abc"
        );
        assert_eq!(
            resolve_redirect_url(base, "https://github.com/other#fragment").unwrap(),
            "https://github.com/other"
        );

        for rejected in [
            "http://objects.githubusercontent.com/a",
            "//evil.com/a",
            "/\\evil.com",
            "relative/path",
            "https://evil.com/a",
            "https://github.com@evil.com/a",
            "",
            "https://github.com/\nX: y",
        ] {
            assert!(
                resolve_redirect_url(base, rejected).is_err(),
                "{rejected:?} should be rejected"
            );
        }
    }

    #[test]
    fn https_url_parser_splits_origin_and_path() {
        assert_eq!(
            parse_https_url("https://github.com/a/b?c=d#frag").unwrap(),
            ("https://github.com".to_owned(), "/a/b?c=d".to_owned())
        );
        assert_eq!(
            parse_https_url("https://github.com").unwrap(),
            ("https://github.com".to_owned(), "/".to_owned())
        );
        assert_eq!(
            parse_https_url("https://github.com?x=1").unwrap(),
            ("https://github.com".to_owned(), "/?x=1".to_owned())
        );
        assert_eq!(
            parse_https_url("https://github.com:8443/x").unwrap(),
            ("https://github.com:8443".to_owned(), "/x".to_owned())
        );
    }
}
