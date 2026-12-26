//! Stateless developer transforms shared by the host and plugin packages.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_INPUT_BYTES: usize = 64 * 1024;
static UUID_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn evaluate(query: &str) -> Option<(String, String, String)> {
    let trimmed = query.trim();
    let lower = trimmed.to_lowercase();

    if matches!(lower.as_str(), "uuid" | "uuid4" | "guid") {
        let value = generate_uuid_v4();
        return Some((value, "生成 UUID v4".to_owned(), "UUID".to_owned()));
    }
    if matches!(lower.as_str(), "ts" | "timestamp" | "now" | "时间戳") {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let secs = now.as_secs();
        let utc = format_unix_utc(secs as i64)?;
        return Some((
            secs.to_string(),
            format!("当前 Unix 时间戳 · {utc} UTC"),
            "时间戳".to_owned(),
        ));
    }
    for prefix in ["ts ", "timestamp ", "时间戳 "] {
        if let Some(rest) = trimmed
            .strip_prefix(prefix)
            .or_else(|| lower.strip_prefix(prefix))
        {
            return eval_timestamp(rest.trim());
        }
    }

    for prefix in ["base64 decode ", "unbase64 ", "b64d "] {
        if let Some(value) = trimmed.strip_prefix(prefix) {
            let decoded = decode_base64(value.trim())?;
            return Some((
                String::from_utf8(decoded).ok()?,
                "Base64 解码".to_owned(),
                "解码".to_owned(),
            ));
        }
    }
    for prefix in ["base64 encode ", "base64 ", "b64 "] {
        if let Some(value) = trimmed.strip_prefix(prefix) {
            return Some((
                encode_base64(value.trim().as_bytes()),
                "Base64 编码".to_owned(),
                "编码".to_owned(),
            ));
        }
    }
    for prefix in ["url encode ", "urlencode ", "encodeuri "] {
        if let Some(value) = trimmed.strip_prefix(prefix) {
            return Some((
                percent_encode(value.trim()),
                "URL 编码".to_owned(),
                "编码".to_owned(),
            ));
        }
    }
    for prefix in ["url decode ", "urldecode ", "decodeuri "] {
        if let Some(value) = trimmed.strip_prefix(prefix) {
            let decoded = percent_decode(value.trim())?;
            return Some((decoded, "URL 解码".to_owned(), "解码".to_owned()));
        }
    }
    if let Some(value) = lower.strip_prefix("hex ") {
        return Some((
            encode_hex(value.trim().as_bytes()),
            "十六进制编码".to_owned(),
            "编码".to_owned(),
        ));
    }
    if let Some(value) = lower.strip_prefix("unhex ") {
        let decoded = decode_hex(value.trim())?;
        return Some((
            String::from_utf8(decoded).ok()?,
            "十六进制解码".to_owned(),
            "解码".to_owned(),
        ));
    }
    if let Some(value) = trimmed.strip_prefix("color ") {
        return color_tools(value.trim());
    }
    if let Some(value) = trimmed.strip_prefix("颜色 ") {
        return color_tools(value.trim());
    }
    None
}

fn mix64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub fn generate_uuid_v4() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let pid = u64::from(std::process::id());
    let seq = UUID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let a = mix64(nanos ^ pid.rotate_left(17) ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let b = mix64(a.wrapping_add(nanos.rotate_right(13)) ^ seq.rotate_left(29));
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn eval_timestamp(arg: &str) -> Option<(String, String, String)> {
    if arg.is_empty() {
        return evaluate("ts");
    }
    let raw = arg.parse::<i64>().ok()?;
    let (secs, unit) = if raw.abs() >= 1_000_000_000_000 {
        (raw.div_euclid(1000), "毫秒时间戳")
    } else {
        (raw, "秒时间戳")
    };
    let utc = format_unix_utc(secs)?;
    Some((
        format!("{utc} UTC"),
        format!("{unit} {raw} 转 UTC"),
        "时间戳".to_owned(),
    ))
}

fn format_unix_utc(secs: i64) -> Option<String> {
    if !(-62_135_596_800..=253_402_300_799).contains(&secs) {
        return None;
    }
    let days = secs.div_euclid(86_400);
    let sec_of_day = secs.rem_euclid(86_400);
    let hour = sec_of_day / 3_600;
    let minute = (sec_of_day % 3_600) / 60;
    let second = sec_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some(format!(
        "{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}"
    ))
}

fn color_tools(input: &str) -> Option<(String, String, String)> {
    let (red, green, blue) = parse_color(input)?;
    let r = u32::from(red);
    let g = u32::from(green);
    let b = u32::from(blue);
    let max = f64::from(red.max(green).max(blue)) / 255.0;
    let min = f64::from(red.min(green).min(blue)) / 255.0;
    let delta = max - min;
    let lightness = (max + min) / 2.0;
    let saturation = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let mut hue = if delta == 0.0 {
        0.0
    } else if max == f64::from(red) / 255.0 {
        60.0 * (((f64::from(green) - f64::from(blue)) / 255.0 / delta) % 6.0)
    } else if max == f64::from(green) / 255.0 {
        60.0 * ((f64::from(blue) - f64::from(red)) / 255.0 / delta + 2.0)
    } else {
        60.0 * ((f64::from(red) - f64::from(green)) / 255.0 / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    let hex = format!("#{red:02X}{green:02X}{blue:02X}");
    let hsl = format!(
        "hsl({:.0} {:.0}% {:.0}%)",
        hue,
        saturation * 100.0,
        lightness * 100.0
    );
    let rgb = format!("rgb({r}, {g}, {b})");
    Some((format!("{hex} · {rgb} · {hsl}"), hex, "颜色".to_owned()))
}

fn parse_color(input: &str) -> Option<(u8, u8, u8)> {
    let value = input.trim().trim_start_matches('#');
    if value.len() == 3 {
        let expand = |c: char| c.to_digit(16).map(|digit| (digit * 17) as u8);
        let mut chars = value.chars();
        return Some((
            expand(chars.next()?)?,
            expand(chars.next()?)?,
            expand(chars.next()?)?,
        ));
    }
    if value.len() == 6 {
        return Some((
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
        ));
    }
    let parts = input
        .trim()
        .trim_start_matches("rgb(")
        .trim_end_matches(')')
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let a = u32::from(chunk[0]);
        let b = chunk.get(1).copied().map_or(0, u32::from);
        let c = chunk.get(2).copied().map_or(0, u32::from);
        let value = (a << 16) | (b << 8) | c;
        output.push(TABLE[((value >> 18) & 63) as usize] as char);
        output.push(TABLE[((value >> 12) & 63) as usize] as char);
        output.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    output
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    if input.len() > MAX_INPUT_BYTES || !input.len().is_multiple_of(4) {
        return None;
    }
    let value = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let a = u32::from(value(chunk[0])?);
        let b = u32::from(value(chunk[1])?);
        let c = if chunk[2] == b'=' {
            0
        } else {
            u32::from(value(chunk[2])?)
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            u32::from(value(chunk[3])?)
        };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        output.push(((triple >> 16) & 255) as u8);
        if chunk[2] != b'=' {
            output.push(((triple >> 8) & 255) as u8);
        }
        if chunk[3] != b'=' {
            output.push((triple & 255) as u8);
        }
    }
    Some(output)
}

fn encode_hex(input: &[u8]) -> String {
    input.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    if !input.len().is_multiple_of(2) || input.len() > MAX_INPUT_BYTES * 2 {
        return None;
    }
    (0..input.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&input[index..index + 2], 16).ok())
        .collect()
}

fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::new();
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(char::from(*byte));
        } else {
            output.push('%');
            output.push(char::from(HEX[usize::from(byte >> 4)]));
            output.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    output
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = (bytes.get(index + 1).copied()? as char).to_digit(16)?;
            let low = (bytes.get(index + 2).copied()? as char).to_digit(16)?;
            output.push((high * 16 + low) as u8);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

#[cfg(test)]
mod tests {
    use super::{
        decode_base64, decode_hex, encode_base64, encode_hex, evaluate, percent_decode,
        percent_encode,
    };

    #[test]
    fn base64_and_hex_round_trip_utf8() {
        let text = "Pipit 你好";
        let encoded = encode_base64(text.as_bytes());
        assert_eq!(
            String::from_utf8(decode_base64(&encoded).unwrap()).unwrap(),
            text
        );
        let hex = encode_hex(text.as_bytes());
        assert_eq!(String::from_utf8(decode_hex(&hex).unwrap()).unwrap(), text);
    }

    #[test]
    fn percent_encoding_round_trips() {
        let text = "a b/你好";
        let encoded = percent_encode(text);
        assert_eq!(percent_decode(&encoded).unwrap(), text);
    }

    #[test]
    fn color_and_transform_prefixes_are_parsed() {
        let color = evaluate("color #ff8800").unwrap();
        assert!(color.0.contains("#FF8800"));
        let encoded = evaluate("base64 hello").unwrap();
        assert_eq!(encoded.0, "aGVsbG8=");
        let decoded = evaluate("base64 decode aGVsbG8=").unwrap();
        assert_eq!(decoded.0, "hello");
    }

    #[test]
    fn generates_uuid_v4_and_converts_timestamps() {
        let u1 = evaluate("uuid").unwrap().0;
        let u2 = evaluate("uuid").unwrap().0;
        assert_eq!(u1.len(), 36);
        assert_ne!(u1, u2);
        assert_eq!(u1.chars().nth(14), Some('4'));

        let now = evaluate("ts").unwrap();
        assert!(now.0.parse::<u64>().unwrap() > 1_700_000_000);
        assert_eq!(evaluate("ts 0").unwrap().0, "1970-01-01 00:00:00 UTC");
        assert_eq!(
            evaluate("ts 1700000000000").unwrap().0,
            "2023-11-14 22:13:20 UTC"
        );
    }
}
