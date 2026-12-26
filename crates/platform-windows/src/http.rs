//! Bounded, synchronous WinHTTP client for the host Capability Broker.
//!
//! Only called on worker/broker threads — never on the UI thread.

#[cfg(any(windows, test))]
const MAX_CONTENT_TYPE_BYTES: usize = 64;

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

#[cfg(windows)]
mod platform {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    };

    use super::build_content_type_header;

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

    pub fn send_http_request(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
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

        // Never follow redirects: a redirected POST could replay the body or
        // signed form data to a host outside the plugin's network allowlist.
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

        Ok((status_code as u16, response))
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
}

pub use platform::send_http_request;

#[cfg(test)]
mod tests {
    use super::build_content_type_header;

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
}
