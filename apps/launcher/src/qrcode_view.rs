use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use qrcode::{QrCode, render::svg::Color};

const MAX_TEXT_BYTES: usize = 4 * 1024;
const MAX_QR_PIXELS: u32 = 512;

pub fn render_svg(text: &str) -> Result<String, String> {
    if text.is_empty() {
        return Err("text is empty".to_owned());
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err("text is too long for a QR code".to_owned());
    }
    let code = QrCode::new(text.as_bytes())
        .map_err(|error| format!("unable to encode QR code: {error}"))?;
    let svg = code
        .render::<Color>()
        .quiet_zone(true)
        .min_dimensions(240, 240)
        .dark_color(Color("#111318"))
        .light_color(Color("#ffffff"))
        .build();
    if svg.len() > 256 * 1024 || code.width() > MAX_QR_PIXELS as usize {
        return Err("generated QR code exceeds the safety limit".to_owned());
    }
    Ok(svg)
}

pub fn write_preview(text: &str) -> Result<PathBuf, String> {
    let svg = render_svg(text)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let path = std::env::temp_dir().join(format!("pipit-qr-{stamp}.html"));
    let escaped = escape_html(text);
    let html = format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Pipit · 二维码</title><style>body{{margin:0;background:#101116;color:#f1f2f5;font-family:'Segoe UI','Microsoft YaHei UI',sans-serif;display:flex;flex-direction:column;align-items:center;justify-content:center;min-height:100vh;gap:20px}}.card{{background:#fff;padding:24px;border-radius:16px;box-shadow:0 18px 60px #0008}}h1{{font-size:18px;font-weight:600;margin:0}}p{{margin:0;max-width:720px;overflow-wrap:anywhere;color:#9da2ad;font-size:13px;text-align:center}}svg{{display:block}}</style></head><body><div class=\"card\">{svg}</div><h1>Pipit · 二维码</h1><p>{escaped}</p></body></html>"
    );
    fs::write(&path, html).map_err(|error| format!("unable to write QR preview: {error}"))?;
    Ok(path)
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::{escape_html, render_svg};

    #[test]
    fn qr_svg_is_bounded_and_contains_svg_markup() {
        let svg = render_svg("https://example.com").expect("QR should render");
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(svg.len() < 256 * 1024);
    }

    #[test]
    fn qr_rejects_empty_and_oversized_text() {
        assert!(render_svg("").is_err());
        assert!(render_svg(&"x".repeat(8 * 1024)).is_err());
    }

    #[test]
    fn html_escape_covers_markup_characters() {
        assert_eq!(escape_html("<a&b>"), "&lt;a&amp;b&gt;");
    }
}
