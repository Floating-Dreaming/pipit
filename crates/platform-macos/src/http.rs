//! Native HTTP is not implemented by the macOS adapter yet.

pub fn send_http_request(
    _method: &str,
    _url: &str,
    _body: &[u8],
    _content_type: Option<&str>,
    _timeout_ms: u32,
    _max_bytes: usize,
) -> Result<(u16, Vec<u8>), String> {
    Err("native HTTP is not implemented by the macOS adapter".to_owned())
}

pub fn send_http_get_follow_redirects(
    _url: &str,
    _timeout_ms: u32,
    _max_bytes: usize,
    _max_redirects: u32,
) -> Result<(u16, Vec<u8>), String> {
    Err("native HTTP is not implemented by the macOS adapter".to_owned())
}
